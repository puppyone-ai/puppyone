//! Keep capacity until an uninterruptible filesystem call actually finishes,
//! even when its caller already timed out or released the last view.
use super::{Presence, session::Values};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Port {
    pending: Arc<AtomicUsize>,
}
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl Port {
    pub(super) fn inspect(
        &self,
        platform: &str,
        identities: &[(&'static str, &'static str)],
        cancel: &AtomicBool,
        timeout: Duration,
        work: impl FnOnce(Arc<AtomicBool>) -> Values + Send + 'static,
    ) -> Values {
        let observations = |presence| identities.iter().map(|(id, _)| (*id, presence)).collect();
        if platform != "darwin" {
            return observations(Presence::Unsupported);
        }
        if cancel.load(Ordering::Relaxed)
            || self
                .pending
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |pending| {
                    (pending < 2).then_some(pending + 1)
                })
                .is_err()
        {
            return observations(Presence::Unknown);
        }
        let permit = Permit(self.pending.clone());
        let signal = Arc::new(AtomicBool::new(false));
        let worker_signal = signal.clone();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("companion-metadata".into())
            .spawn(move || {
                let values = work(worker_signal);
                drop(permit);
                let _ = tx.send(values);
            });
        if worker.is_err() {
            return observations(Presence::Unknown);
        }
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                signal.store(true, Ordering::Relaxed);
                return observations(Presence::Unknown);
            }
            match rx.recv_timeout(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(10)),
            ) {
                Ok(values) => {
                    return if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                        observations(Presence::Unknown)
                    } else {
                        values
                    };
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return observations(Presence::Unknown);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/platform/unit/po_platform/local_agent_setup/companion/io.rs"]
mod unit_tests;
