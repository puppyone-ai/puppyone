//! Process-wide single-flight wake coordinator for Cloud Compute sandboxes
//! (`src/app/ARCHITECTURE.md` §1).
//!
//! Ensures that concurrent wake attempts for the exact same Cloud Machine
//! `(api_url, user, project_id)` — for example, a background `IntentWakeRouter`
//! pre-warm (`opening::prepare`) racing in the exact same millisecond as a cold
//! `Client::submit -> BrokerTransport::ensure_workbench` — physically issue at
//! most ONE `POST /projects/{id}/workbench`.
//!
//! Design guarantees:
//! - **Cancellation-safe followers**: waiting threads wake every 25ms to check
//!   their own [`Cancellation`] token so cancelling a follower returns
//!   immediately without affecting the leader or other followers.
//! - **RAII panic/cancel safety**: [`WakeLeaderGuard`] marks the slot finished
//!   and notifies all waiters on drop even if the leader cancels, errors, or
//!   panics, preventing deadlocks permanently.
//! - **Clean re-election**: if the leader was cancelled or failed before
//!   producing a running workbench ID, followers re-acquire leadership and retry
//!   their own path rather than propagating another caller's cancellation.
use crate::cloud::auth::{Cancellation, Error as AuthError, model::Binding};
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::Duration,
};

/// Key scoping single-flight wake coordination to one exact signed-in broker
/// session `(api, user, instance, epoch)` + `project`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct WakeKey {
    api: String,
    user: String,
    instance: uuid::Uuid,
    epoch: u64,
    project: String,
}

impl WakeKey {
    pub(super) fn from_binding(binding: &Binding, project: &str) -> Self {
        Self {
            api: binding.environment.api().to_owned(),
            user: binding.user.clone(),
            instance: binding.instance,
            epoch: binding.epoch,
            project: project.to_owned(),
        }
    }
}

/// Shared outcome published by the single-flight leader when its wake attempt
/// settles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WakeOutcome {
    /// A running workbench handle is ready for immediate reuse.
    Ready { id: String },
    /// Leader ended without a ready workbench (cancelled, timed out, or failed);
    /// followers should independently inspect/proceed.
    Retry,
}

struct FlightState {
    finished: bool,
    outcome: WakeOutcome,
}

struct Flight {
    state: Mutex<FlightState>,
    ready: Condvar,
}

impl Flight {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FlightState {
                finished: false,
                outcome: WakeOutcome::Retry,
            }),
            ready: Condvar::new(),
        })
    }

    fn complete(&self, outcome: WakeOutcome) {
        let mut guard = self.state.lock().unwrap();
        if !guard.finished {
            guard.outcome = outcome;
            guard.finished = true;
            self.ready.notify_all();
        }
    }

    fn wait(&self, cancel: &Cancellation) -> Result<WakeOutcome, AuthError> {
        let mut guard = self.state.lock().unwrap();
        while !guard.finished {
            cancel.check()?;
            let (next, _) = self
                .ready
                .wait_timeout(guard, Duration::from_millis(25))
                .unwrap();
            guard = next;
        }
        Ok(guard.outcome.clone())
    }
}

fn flights() -> &'static Mutex<HashMap<WakeKey, Arc<Flight>>> {
    static FLIGHTS: OnceLock<Mutex<HashMap<WakeKey, Arc<Flight>>>> = OnceLock::new();
    FLIGHTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// RAII handle held by the single-flight leader for `(binding, project)`.
/// Publishes [`WakeOutcome::Retry`] and removes the flight entry on drop unless
/// [`Self::finish_ready`] was already called.
pub(super) struct WakeLeaderGuard {
    key: WakeKey,
    flight: Arc<Flight>,
    completed: bool,
}

impl WakeLeaderGuard {
    /// Publishes a live running workbench `id` to all waiting followers and
    /// releases the single-flight slot.
    pub(super) fn finish_ready(mut self, id: String) {
        self.completed = true;
        remove_flight(&self.key, &self.flight);
        self.flight.complete(WakeOutcome::Ready { id });
    }
}

impl Drop for WakeLeaderGuard {
    fn drop(&mut self) {
        if !self.completed {
            remove_flight(&self.key, &self.flight);
            self.flight.complete(WakeOutcome::Retry);
        }
    }
}

fn remove_flight(key: &WakeKey, flight: &Arc<Flight>) {
    let mut map = flights().lock().unwrap();
    if map
        .get(key)
        .is_some_and(|existing| Arc::ptr_eq(existing, flight))
    {
        map.remove(key);
    }
}

/// Role returned by [`acquire`]: either this thread is the Leader responsible
/// for issuing the single `POST /workbench` wake, or a Follower that already
/// received the leader's running `workbench_id`.
pub(super) enum WakeSlot {
    /// Caller owns the wake slot and must run the wake handshake (releasing via
    /// [`WakeLeaderGuard::finish_ready`] or drop).
    Leader(WakeLeaderGuard),
    /// Another in-process caller already woke this exact Cloud Machine to
    /// `running` with `workbench_id`.
    JoinedReady { id: String },
}

/// Acquires single-flight leadership for waking `(binding, project)`, or waits
/// for an in-flight leader on the same Cloud Machine to finish.
///
/// - If a leader completes with `Ready { id }`, returns `Ok(WakeSlot::JoinedReady { id })`.
/// - If a leader cancels/fails (`Retry`), this caller loops and cleanly becomes
///   the new leader (subject to its own `cancel` token).
pub(super) fn acquire(
    binding: &Binding,
    project: &str,
    cancel: &Cancellation,
) -> Result<WakeSlot, AuthError> {
    let key = WakeKey::from_binding(binding, project);
    loop {
        cancel.check()?;
        let maybe_follower = {
            let mut map = flights().lock().unwrap();
            if let Some(existing) = map.get(&key).cloned() {
                Some(existing)
            } else {
                let flight = Flight::new();
                map.insert(key.clone(), flight.clone());
                return Ok(WakeSlot::Leader(WakeLeaderGuard {
                    key,
                    flight,
                    completed: false,
                }));
            }
        };
        if let Some(flight) = maybe_follower {
            match flight.wait(cancel)? {
                WakeOutcome::Ready { id } => return Ok(WakeSlot::JoinedReady { id }),
                WakeOutcome::Retry => continue,
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::cloud::auth;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn concurrent_callers_share_one_leader_and_receive_ready_id() {
        let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
        let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
        let binding = broker.signed_in_binding().expect("binding");
        let project = format!("sf-shared-{}", uuid::Uuid::new_v4());
        let leader_count = Arc::new(AtomicUsize::new(0));
        let joined_count = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(std::sync::Barrier::new(4));

        let mut handles = Vec::new();
        for _ in 0..4 {
            let binding = binding.clone();
            let project = project.clone();
            let leader_count = leader_count.clone();
            let joined_count = joined_count.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let cancel = Cancellation::default();
                barrier.wait();
                match acquire(&binding, &project, &cancel).unwrap() {
                    WakeSlot::Leader(guard) => {
                        leader_count.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(60));
                        guard.finish_ready("wb-single-flight".into());
                        "wb-single-flight".to_owned()
                    }
                    WakeSlot::JoinedReady { id } => {
                        joined_count.fetch_add(1, Ordering::SeqCst);
                        id
                    }
                }
            }));
        }

        for h in handles {
            assert_eq!(h.join().unwrap(), "wb-single-flight");
        }
        assert_eq!(leader_count.load(Ordering::SeqCst), 1);
        assert_eq!(joined_count.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn cancelling_a_follower_unblocks_immediately_without_affecting_leader() {
        let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
        let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
        let binding = broker.signed_in_binding().expect("binding");
        let project = format!("sf-cancel-{}", uuid::Uuid::new_v4());

        let leader_cancel = Cancellation::default();
        let WakeSlot::Leader(guard) = acquire(&binding, &project, &leader_cancel).unwrap() else {
            panic!("first caller must be leader");
        };

        let follower_cancel = Cancellation::default();
        let follower_cancel_trigger = follower_cancel.clone();
        let b2 = binding.clone();
        let p2 = project.clone();
        let follower = std::thread::spawn(move || acquire(&b2, &p2, &follower_cancel));
        std::thread::sleep(Duration::from_millis(30));
        follower_cancel_trigger.cancel();
        let res = follower.join().unwrap();
        assert!(matches!(res, Err(AuthError::Cancelled)));

        guard.finish_ready("wb-still-good".into());
    }

    #[test]
    fn dropped_leader_cleanly_elects_follower_without_deadlock() {
        let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
        let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
        let binding = broker.signed_in_binding().expect("binding");
        let project = format!("sf-drop-{}", uuid::Uuid::new_v4());

        let cancel = Cancellation::default();
        let WakeSlot::Leader(guard) = acquire(&binding, &project, &cancel).unwrap() else {
            panic!("first caller must be leader");
        };

        let b2 = binding.clone();
        let p2 = project.clone();
        let follower = std::thread::spawn(move || {
            let c = Cancellation::default();
            match acquire(&b2, &p2, &c).unwrap() {
                WakeSlot::Leader(g2) => {
                    g2.finish_ready("wb-re-elected".into());
                    true
                }
                WakeSlot::JoinedReady { .. } => false,
            }
        });
        std::thread::sleep(Duration::from_millis(30));
        // Leader drops without calling finish_ready (simulates cancel/failure).
        drop(guard);
        assert!(
            follower.join().unwrap(),
            "follower must be elected as new leader"
        );
    }
}
