//! The product's idle auto-save policy. Timing cannot bypass the Working
//! Copy's conflict checks, snapshot validation or close/drain barriers.
use std::time::{Duration, Instant};

pub(super) const IDLE: Duration = Duration::from_millis(800);
pub(super) const MAX_WAIT: Duration = Duration::from_millis(2000);
pub(super) const SLOW_SAVE: Duration = Duration::from_millis(1500);

pub(super) struct Scheduler {
    idle: Duration,
    max_wait: Duration,
    first: Option<Instant>,
    due: Option<Instant>,
}
impl Default for Scheduler {
    fn default() -> Self {
        Self::new(IDLE, MAX_WAIT)
    }
}
impl Scheduler {
    pub fn new(idle: Duration, max_wait: Duration) -> Self {
        Self {
            idle,
            max_wait,
            first: None,
            due: None,
        }
    }
    pub fn schedule(&mut self, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + self.idle).min(first + self.max_wait));
    }
    pub fn delay(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.cancel();
            true
        } else {
            false
        }
    }
    pub fn flush(&mut self) -> bool {
        let pending = self.due.is_some();
        self.cancel();
        pending
    }
    pub fn cancel(&mut self) {
        self.first = None;
        self.due = None;
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/editor/unit/po_file_bench/documents/auto_save.rs"]
mod unit_tests;
