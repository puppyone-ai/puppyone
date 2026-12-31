//! One foreground reader. The provider coalesces events while Swift is busy.
//! A notification grants no write and never carries another file's contents.
use super::{Mobile, MobileError, Origin, SharedFolder, Workspace, blocking, cloud, failed};
use po_client::application::workspace::{Subscription, contracts::RelativePath, ports::WatchEvent};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

#[derive(uniffi::Object)]
pub struct MobileFileWatch {
    origin: Origin,
    ws: Arc<Workspace>,
    path: RelativePath,
    subscription: Option<Subscription>,
    wake: Arc<Notify>,
    stopped: AtomicBool,
}

fn observe(
    origin: Origin,
    ws: Arc<Workspace>,
    path: String,
) -> Result<Arc<MobileFileWatch>, MobileError> {
    origin.check(&ws, false)?;
    let path = RelativePath::new(Path::new(&path)).map_err(failed)?;
    if path.is_root() {
        return Err(failed("A file path is required."));
    }
    let wake = Arc::new(Notify::new());
    // Home intentionally does not recursively watch the user's whole disk.
    // Revalidate only the open nested document while it is on screen.
    let nested_home = matches!(&origin, Origin::Personal(folder) if folder.is_home)
        && path.as_path().components().count() > 1;
    let subscription = if nested_home || !ws.capabilities().watch {
        wake.notify_one();
        None
    } else {
        let signal = wake.clone();
        Some(
            ws.watch_root(Arc::new(move || signal.notify_one()))
                .map_err(|error| origin.problem(&ws, error))?,
        )
    };
    Ok(Arc::new(MobileFileWatch {
        origin,
        ws,
        path,
        subscription,
        wake,
        stopped: AtomicBool::new(false),
    }))
}

#[uniffi::export]
impl MobileFileWatch {
    /// Single consumer. Both providers invalidate immediately on registration
    /// and again on reconnect, covering the gap after the initial read.
    pub async fn next_change(&self, visible_bytes: u64) -> Result<bool, MobileError> {
        while !self.stopped.load(Ordering::Acquire) {
            if let Some(subscription) = &self.subscription {
                self.wake.notified().await;
                if self.stopped.load(Ordering::Acquire) {
                    return Ok(false);
                }
                match subscription.next() {
                    Some(WatchEvent::Invalidated) => {}
                    Some(WatchEvent::Changed(paths)) => {
                        if !paths
                            .iter()
                            .any(|p| self.path.as_path().starts_with(p.as_path()))
                        {
                            continue;
                        }
                    }
                    Some(WatchEvent::Failed(error)) => return Err(failed(error)),
                    None => continue,
                }
            } else {
                // Older hosts only support full-file reads. Bound transfer
                // volume for large previews without slowing down small notes.
                let millis = match visible_bytes {
                    0..=32768 => 1250,
                    32769..=131072 => 3000,
                    131073..=524288 => 8000,
                    _ => 20000,
                };
                let wait = {
                    let _entered = crate::runtime::get().enter();
                    tokio::time::timeout(Duration::from_millis(millis), self.wake.notified())
                };
                let _ = wait.await;
                if self.stopped.load(Ordering::Acquire) {
                    return Ok(false);
                }
            }
            self.origin.check(&self.ws, false)?;
            return Ok(true);
        }
        Ok(false)
    }

    // Swift task cancellation does not automatically cancel a UniFFI future.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.wake.notify_one();
    }
}

#[uniffi::export]
impl SharedFolder {
    pub async fn watch_file(
        self: Arc<Self>,
        path: String,
    ) -> Result<Arc<MobileFileWatch>, MobileError> {
        blocking(move || {
            let ws = self.file_workspace(false)?;
            observe(Origin::Personal(self), ws, path)
        })
        .await
    }
}

#[uniffi::export]
impl Mobile {
    pub async fn watch_file(
        &self,
        target: crate::MachineTarget,
        path: String,
    ) -> Result<Arc<MobileFileWatch>, MobileError> {
        let shared = self.shared.clone();
        blocking(move || {
            let (origin, ws) = cloud(&shared, target)?;
            observe(origin, ws, path)
        })
        .await
    }
}
