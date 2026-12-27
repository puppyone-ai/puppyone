//! Application-scoped companion evidence. Explicit installation generations
//! advance discovery; mounting another view never expires completed evidence.
use super::Presence;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub type Values = Vec<(&'static str, Presence)>;
#[derive(Clone)]
pub struct Scan {
    pub revision: u64,
    pub installation_generation: u64,
    pub cancel: Arc<AtomicBool>,
}
struct Evidence {
    revision: u64,
    installation_generation: u64,
    values: Values,
}
#[derive(Default)]
pub struct Session {
    revision: u64,
    active: Option<Scan>,
    queued: Option<u64>,
    cache: Option<Evidence>,
    disposed: bool,
}
impl Session {
    /// Return a new scan only to its leader. Other views join the active scan,
    /// or coalesce a single follow-up to the newest explicit generation.
    pub fn discover(&mut self, generation: u64) -> Option<Scan> {
        if self.disposed || generation == 0 {
            return None;
        }
        if let Some(active) = &self.active {
            if active.cancel.load(Ordering::Relaxed) || generation > active.installation_generation
            {
                self.queued = Some(self.queued.unwrap_or(0).max(generation));
            }
            return None;
        }
        if self
            .cache
            .as_ref()
            .is_some_and(|c| generation <= c.installation_generation)
        {
            return None;
        }
        self.revision += 1;
        let scan = Scan {
            revision: self.revision,
            installation_generation: generation,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        self.active = Some(scan.clone());
        Some(scan)
    }
    /// A canceled/retired result never replaces completed evidence. Completing
    /// the leader starts at most one queued scan, without overlapping workers.
    pub fn complete(&mut self, scan: &Scan, values: Values) -> Option<Scan> {
        if self
            .active
            .as_ref()
            .is_none_or(|a| a.revision != scan.revision || !Arc::ptr_eq(&a.cancel, &scan.cancel))
        {
            return None;
        }
        self.active = None;
        if !self.disposed && !scan.cancel.load(Ordering::Relaxed) {
            self.cache = Some(Evidence {
                revision: scan.revision,
                installation_generation: scan.installation_generation,
                values,
            });
        }
        self.queued.take().and_then(|g| self.discover(g))
    }
    pub fn current(&self) -> Option<(u64, &Values)> {
        if self.disposed || self.is_scanning() {
            return None;
        }
        self.cache.as_ref().map(|c| (c.revision, &c.values))
    }
    pub fn is_current(&self, revision: u64) -> bool {
        self.current()
            .is_some_and(|(current, _)| current == revision)
    }
    pub fn is_scanning(&self) -> bool {
        self.active.is_some() || self.queued.is_some()
    }
    /// Last enabled view released: cancel work, retaining completed evidence.
    pub fn cancel(&mut self) {
        if let Some(active) = &self.active {
            active.cancel.store(true, Ordering::Relaxed);
        }
        self.queued = None;
    }
    pub fn dispose(&mut self) {
        self.disposed = true;
        self.cancel();
        self.cache = None;
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/platform/unit/po_platform/local_agent_setup/companion/session.rs"]
mod unit_tests;
