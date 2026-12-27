//! One linearization point decides whether cancellation or publication wins.
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
const ACTIVE: u8 = 0;
const PUBLISHING: u8 = 1;
const FINISHED: u8 = 2;
const CANCELLED: u8 = 3;

pub struct Publication {
    cancelled: Arc<AtomicBool>,
    phase: AtomicU8,
    changed: async_channel::Sender<()>,
}
impl Publication {
    pub fn new(cancelled: Arc<AtomicBool>) -> (Self, async_channel::Receiver<()>) {
        let (changed, events) = async_channel::bounded(1);
        (
            Self {
                cancelled,
                phase: AtomicU8::new(ACTIVE),
                changed,
            },
            events,
        )
    }
    pub fn publishing(&self) -> bool {
        self.phase.load(Ordering::Acquire) == PUBLISHING
    }
    pub(super) fn cancellation(&self) -> &AtomicBool {
        &self.cancelled
    }
    /// False means publication already owns the boundary; callers must keep
    /// the dialog and wait for its result instead of claiming cancellation.
    pub fn cancel(&self) -> bool {
        loop {
            let phase = self.phase.load(Ordering::Acquire);
            if phase == PUBLISHING {
                return false;
            }
            if phase == CANCELLED
                || self
                    .phase
                    .compare_exchange(phase, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                self.cancelled.store(true, Ordering::Release);
                let _ = self.changed.try_send(());
                return true;
            }
        }
    }
    /// Run the indivisible publication step after winning against cancellation.
    /// The guard also restores the phase and notifies the UI on an error/panic.
    pub fn commit<T>(&self, operation: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if self.cancelled.load(Ordering::Acquire)
            || self
                .phase
                .compare_exchange(ACTIVE, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err("Repository cloning was cancelled.".into());
        }
        struct Finish<'a>(&'a Publication);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.phase.store(FINISHED, Ordering::Release);
                let _ = self.0.changed.try_send(());
            }
        }
        let _finish = Finish(self);
        let _ = self.changed.try_send(());
        operation()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/repository_import/publication.rs"]
mod integration_tests;
