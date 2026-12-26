//! Repository metadata events are invalidation hints. A bounded snapshot
//! reconciles silent native streams; recoverable failures rearm with backoff.
//! Subscriptions share a repository worker and retire only their own token.
use super::git::git_read;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool, mpsc},
};

mod snapshot;
mod subscriptions;
mod worker;
#[cfg(all(test, unix))]
use snapshot::snapshot;
pub use subscriptions::{GitWatch, invalidate_working_tree};

/// Dropping the subscription wakes and stops its worker.
struct WorkerHandle {
    stop: mpsc::Sender<worker::Signal>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = self.stop.send(worker::Signal::Stop);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Identity {
    top_level: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
}
fn identity(root: &Path) -> Result<Identity, String> {
    let bytes = git_read(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
        None,
        &AtomicBool::new(false),
    )?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut paths = text
        .lines()
        .map(PathBuf::from)
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p));
    let result = Identity {
        top_level: paths.next().ok_or("no worktree root")?,
        git_dir: paths.next().ok_or("no Git directory")?,
        common_dir: paths.next().ok_or("no common directory")?,
    };
    if [&result.top_level, &result.git_dir, &result.common_dir]
        .iter()
        .any(|p| !p.is_absolute())
    {
        return Err("Git metadata identity must be absolute".into());
    }
    Ok(result)
}
#[cfg(all(test, unix))]
fn directories(root: &Path) -> Result<(PathBuf, PathBuf), String> {
    identity(root).map(|i| (i.git_dir, i.common_dir))
}

pub fn watch(
    root: &Path,
    noise: fn(&str) -> bool,
    changed: impl Fn() + Send + 'static,
) -> Result<GitWatch, String> {
    subscriptions::watch(root, noise, changed)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/source-control/integration/po_platform/git_watch.rs"]
mod integration_tests;
