//! `EditorTaskScheduler` (`src/shared-ui/editor/runtime/EditorTaskScheduler.ts`):
//! versioned admission for bounded editor work (format parsing, page
//! rendering, conversion). Work runs on worker threads; this owner decides
//! when it may start, how many run at once and when an exit is confirmed.
//!
//! The policy bounds logical allocations; it is not an OS memory quota
//! (`host_budget` samples real processes). Interactive work starts first;
//! equal priorities rotate owners and waiting ages a job upward, so
//! background work cannot starve. Cancellation is cooperative: a running
//! lease observes `Lease::cancelled()` and its drop is the exit receipt.
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// `EDITOR_TASK_POLICY` version 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub version: u32,
    pub max_active: usize,
    pub max_per_owner: usize,
    pub max_per_scope: usize,
    pub max_background: usize,
    pub max_queued: usize,
    pub max_background_queued: usize,
    pub max_queued_bytes: u64,
    pub queue_timeout: Duration,
    pub start_timeout: Duration,
    pub exit_timeout: Duration,
    pub aging: Duration,
}
pub const POLICY: Policy = Policy {
    version: 1,
    max_active: 4,
    max_per_owner: 1,
    max_per_scope: 2,
    max_background: 1,
    max_queued: 32,
    max_background_queued: 8,
    max_queued_bytes: 128 * 1024 * 1024,
    queue_timeout: Duration::from_millis(30_000),
    start_timeout: Duration::from_millis(5_000),
    exit_timeout: Duration::from_millis(2_000),
    aging: Duration::from_millis(5_000),
};

/// `EditorTaskOwner`: scope (e.g. a window or Cloud lease), instance (one
/// document/viewer) and generation (bumped when its input is replaced).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Owner {
    pub scope: String,
    pub instance: String,
    pub generation: u64,
}
impl Owner {
    pub fn new(scope: impl Into<String>, instance: impl Into<String>, generation: u64) -> Self {
        Self {
            scope: scope.into(),
            instance: instance.into(),
            generation,
        }
    }
    fn key(&self) -> (&str, &str) {
        (&self.scope, &self.instance)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Interactive,
    Background,
}
#[derive(Clone, Debug)]
pub struct Request {
    pub owner: Owner,
    pub kind: &'static str,
    pub input_bytes: u64,
    pub max_input_bytes: u64,
    pub priority: Priority,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Starting,
    Running,
    Cancelling,
    ExitUnconfirmed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// "Editor task input exceeds its budget."
    OverBudget,
    /// "The editor task queue is full."
    QueueFull,
    /// The queue or startup deadline passed.
    TimedOut,
    /// Cancelled or retired before it ran.
    Cancelled,
    /// A closing window holds admission (`holdEditorRuntimeAdmission`).
    Closing,
}
impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::OverBudget => "Editor task input exceeds its budget.",
            Self::QueueFull => "The editor task queue is full.",
            Self::TimedOut => "Editor task queue timed out.",
            Self::Cancelled => "Editor task cancelled.",
            Self::Closing => "The editor window is closing.",
        })
    }
}
impl std::error::Error for Rejection {}

#[derive(Debug)]
struct Job {
    request: Request,
    state: State,
    queued_at: Instant,
    started_at: Option<Instant>,
    cancel: Arc<AtomicBool>,
    rejected: Option<Rejection>,
}
#[derive(Debug, Default)]
struct Inner {
    jobs: BTreeMap<u64, Job>,
    sequence: u64,
    last_owner: Option<(String, String)>,
    holds: usize,
}
struct Shared {
    policy: Policy,
    inner: Mutex<Inner>,
    changed: Condvar,
}

/// One scheduler per application; cheap to clone.
#[derive(Clone)]
pub struct Scheduler(Arc<Shared>);
impl Default for Scheduler {
    fn default() -> Self {
        Self::new(POLICY)
    }
}
/// A diagnostic row (`snapshot()`), also what a close barrier waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub owner: Owner,
    pub kind: &'static str,
    pub state: State,
}

impl Scheduler {
    pub fn new(policy: Policy) -> Self {
        Self(Arc::new(Shared {
            policy,
            inner: Mutex::new(Inner::default()),
            changed: Condvar::new(),
        }))
    }
    /// The process-wide scheduler.
    pub fn global() -> &'static Scheduler {
        static GLOBAL: std::sync::OnceLock<Scheduler> = std::sync::OnceLock::new();
        GLOBAL.get_or_init(Scheduler::default)
    }
    #[cfg(test)]
    pub fn snapshot(&self) -> Vec<Entry> {
        let inner = self.0.inner.lock().unwrap();
        inner
            .jobs
            .iter()
            .map(|(id, job)| Entry {
                id: *id,
                owner: job.request.owner.clone(),
                kind: job.request.kind,
                state: job.state,
            })
            .collect()
    }
    /// Admits `request` to the queue and blocks the calling worker until it
    /// may start. The returned lease's drop confirms the exit.
    pub fn acquire(&self, request: Request) -> Result<Lease, Rejection> {
        let policy = self.0.policy;
        if request.max_input_bytes == 0 || request.input_bytes > request.max_input_bytes {
            return Err(Rejection::OverBudget);
        }
        let mut inner = self.0.inner.lock().unwrap();
        if inner.holds > 0 {
            return Err(Rejection::Closing);
        }
        let queued: Vec<&Job> = inner
            .jobs
            .values()
            .filter(|j| j.state == State::Queued)
            .collect();
        let background = queued
            .iter()
            .filter(|j| j.request.priority == Priority::Background)
            .count();
        let bytes: u64 = queued.iter().map(|j| j.request.input_bytes).sum();
        if (request.priority == Priority::Background && background >= policy.max_background_queued)
            || queued.len() >= policy.max_queued
            || bytes + request.input_bytes > policy.max_queued_bytes
        {
            return Err(Rejection::QueueFull);
        }
        inner.sequence += 1;
        let id = inner.sequence;
        let cancel = Arc::new(AtomicBool::new(false));
        inner.jobs.insert(
            id,
            Job {
                request,
                state: State::Queued,
                queued_at: Instant::now(),
                started_at: None,
                cancel: cancel.clone(),
                rejected: None,
            },
        );
        self.pump(&mut inner);
        loop {
            let job = inner
                .jobs
                .get_mut(&id)
                .expect("job stays registered while waiting");
            if let Some(rejection) = job.rejected.clone() {
                inner.jobs.remove(&id);
                self.pump(&mut inner);
                self.0.changed.notify_all();
                return Err(rejection);
            }
            if job.state == State::Starting {
                job.state = State::Running;
                self.0.changed.notify_all();
                return Ok(Lease {
                    scheduler: self.clone(),
                    id,
                    cancel,
                });
            }
            let waited = job.queued_at.elapsed();
            if waited >= policy.queue_timeout {
                job.rejected = Some(Rejection::TimedOut);
                continue;
            }
            let (next, _) = self
                .0
                .changed
                .wait_timeout(inner, policy.queue_timeout - waited)
                .unwrap();
            inner = next;
        }
    }
    /// `retire(owner)`: cancel every job of `scope` (optionally one instance
    /// or generation) and wait up to `exit_timeout` for running leases to drop.
    /// `Err` lists the jobs whose exit is not confirmed; they keep their slots.
    pub fn retire(
        &self,
        scope: &str,
        instance: Option<&str>,
        generation: Option<u64>,
    ) -> Result<(), Vec<Entry>> {
        let matches = |job: &Job| {
            job.request.owner.scope == scope
                && instance.is_none_or(|i| job.request.owner.instance == i)
                && generation.is_none_or(|g| job.request.owner.generation == g)
        };
        let mut inner = self.0.inner.lock().unwrap();
        for job in inner.jobs.values_mut().filter(|j| matches(j)) {
            job.cancel.store(true, Ordering::Release);
            match job.state {
                State::Queued => job.rejected = Some(Rejection::Cancelled),
                State::Running => job.state = State::Cancelling,
                _ => {}
            }
        }
        self.0.changed.notify_all();
        let deadline = Instant::now() + self.0.policy.exit_timeout;
        loop {
            let remaining: Vec<u64> = inner
                .jobs
                .iter()
                .filter(|(_, j)| matches(j) && j.rejected.is_none())
                .map(|(id, _)| *id)
                .collect();
            if remaining.is_empty() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                for id in &remaining {
                    if let Some(job) = inner.jobs.get_mut(id) {
                        job.state = State::ExitUnconfirmed;
                    }
                }
                return Err(remaining
                    .iter()
                    .filter_map(|id| {
                        inner.jobs.get(id).map(|job| Entry {
                            id: *id,
                            owner: job.request.owner.clone(),
                            kind: job.request.kind,
                            state: job.state,
                        })
                    })
                    .collect());
            }
            inner = self
                .0
                .changed
                .wait_timeout(inner, deadline - now)
                .unwrap()
                .0;
        }
    }
    /// `holdEditorRuntimeAdmission`: a closing window blocks new allocations
    /// until the returned hold drops.
    pub fn hold_admission(&self) -> AdmissionHold {
        self.0.inner.lock().unwrap().holds += 1;
        AdmissionHold(self.clone())
    }
    fn release(&self, id: u64) {
        let mut inner = self.0.inner.lock().unwrap();
        inner.jobs.remove(&id);
        self.pump(&mut inner);
        self.0.changed.notify_all();
    }
    /// Starts queued jobs while slots allow, highest score first.
    fn pump(&self, inner: &mut Inner) {
        let policy = self.0.policy;
        let now = Instant::now();
        // A startup that did not reach a worker in time gives its slot back.
        for job in inner.jobs.values_mut() {
            if job.state == State::Starting
                && job
                    .started_at
                    .is_some_and(|t| now - t >= policy.start_timeout)
            {
                job.rejected = Some(Rejection::TimedOut);
                job.state = State::Queued;
            }
        }
        let active = |inner: &Inner| -> Vec<(Owner, Priority)> {
            inner
                .jobs
                .values()
                .filter(|j| j.state != State::Queued && j.rejected.is_none())
                .map(|j| (j.request.owner.clone(), j.request.priority))
                .collect()
        };
        let mut running = active(inner);
        if running.len() >= policy.max_active {
            return;
        }
        let aging = policy.aging.as_millis().max(1);
        let score = |job: &Job| {
            u128::from(job.request.priority == Priority::Interactive)
                + now.duration_since(job.queued_at).as_millis() / aging
        };
        let last = inner.last_owner.clone();
        let mut candidates: Vec<u64> = inner
            .jobs
            .iter()
            .filter(|(_, j)| j.state == State::Queued && j.rejected.is_none())
            .map(|(id, _)| *id)
            .collect();
        candidates.sort_by(|a, b| {
            let (ja, jb) = (&inner.jobs[a], &inner.jobs[b]);
            let is_last = |j: &Job| {
                last.as_ref()
                    .is_some_and(|(s, i)| j.request.owner.key() == (s.as_str(), i.as_str()))
            };
            score(jb)
                .cmp(&score(ja))
                .then(is_last(ja).cmp(&is_last(jb)))
                .then(ja.queued_at.cmp(&jb.queued_at))
                .then(a.cmp(b))
        });
        for id in candidates {
            if running.len() >= policy.max_active {
                break;
            }
            let job = &inner.jobs[&id];
            let owner = job.request.owner.clone();
            if running
                .iter()
                .filter(|(o, _)| o.key() == owner.key())
                .count()
                >= policy.max_per_owner
            {
                continue;
            }
            if running
                .iter()
                .filter(|(o, _)| o.scope == owner.scope)
                .count()
                >= policy.max_per_scope
            {
                continue;
            }
            if job.request.priority == Priority::Background
                && running
                    .iter()
                    .filter(|(_, p)| *p == Priority::Background)
                    .count()
                    >= policy.max_background
            {
                continue;
            }
            running.push((owner.clone(), job.request.priority));
            let job = inner.jobs.get_mut(&id).unwrap();
            job.state = State::Starting;
            job.started_at = Some(now);
            inner.last_owner = Some((owner.scope, owner.instance));
        }
    }
}

/// The running allocation. Dropping it is the exit receipt.
pub struct Lease {
    scheduler: Scheduler,
    id: u64,
    cancel: Arc<AtomicBool>,
}
impl Lease {
    /// Cooperative cancellation: retirement, window close or a replaced input.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.scheduler.release(self.id);
    }
}
pub struct AdmissionHold(Scheduler);
impl Drop for AdmissionHold {
    fn drop(&mut self) {
        let mut inner = self.0.0.inner.lock().unwrap();
        inner.holds = inner.holds.saturating_sub(1);
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/unit/po_platform/tasks.rs"]
mod unit_tests;
