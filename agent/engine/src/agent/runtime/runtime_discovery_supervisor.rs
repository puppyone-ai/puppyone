//! `runtime/runtime-discovery-supervisor.mjs`: host-owned deadline and one
//! outstanding native probe per runtime.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::tasks::{CancelSignal, Canceller, SharedTask, shared};
use crate::agent::tooling::connections::runtime_discovery_cache::is_transient;
use futures_util::future::LocalBoxFuture;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::task::spawn_local;
use tokio::time::Instant;

pub const DEFAULT_RUNTIME_DISCOVERY_TIMEOUT_MS: u64 = 15_000;

// These are minimum intervals between requests, not scheduled retries.
const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(300)];

pub(crate) struct ProbeFailure<T> {
    attempts: usize,
    retry_at: Option<Instant>,
    pub(crate) result: T,
}

impl<T> ProbeFailure<T> {
    pub(crate) fn next(previous: Option<&Self>, result: T) -> Self {
        let attempts = previous.map_or(0, |failure| failure.attempts);
        Self {
            attempts: attempts.saturating_add(1),
            retry_at: RETRY_DELAYS
                .get(attempts)
                .map(|delay| Instant::now() + *delay),
            result,
        }
    }

    pub(crate) fn blocked(&self) -> bool {
        self.retry_at
            .is_none_or(|retry_at| Instant::now() < retry_at)
    }
}

impl ProbeFailure<AgentResult<Value>> {
    fn prevent_relaunch(&mut self) {
        if let Ok(Value::Object(row)) = &mut self.result {
            row.remove("inspectionFallback");
            row.remove("environment");
            row.remove("executablePath");
            if self.retry_at.is_none() {
                row.insert(
                    "message".into(),
                    "Automatic checks paused after repeated failures. Refresh to try again.".into(),
                );
            }
        }
    }
}

struct Flight {
    controller: Canceller,
    result: SharedTask<AgentResult<Value>>,
    native: SharedTask<AgentResult<Value>>,
}

#[derive(Clone)]
pub struct RuntimeDiscoverySupervisor(Rc<State>);

struct State {
    timeout_ms: u64,
    flights: RefCell<HashMap<String, Rc<Flight>>>,
    failures: RefCell<HashMap<String, ProbeFailure<AgentResult<Value>>>>,
    disposed: Cell<bool>,
}

impl State {
    // Count one result per native flight, regardless of how many windows joined it.
    fn record(&self, id: &str, result: &AgentResult<Value>) {
        if self.disposed.get() {
            return;
        }
        let mut failures = self.failures.borrow_mut();
        match result {
            Err(error) if error.name.as_deref() == Some("AbortError") => return,
            Ok(value) if !is_transient(value) => {
                failures.remove(id);
                return;
            }
            _ => {}
        }
        let mut failure = ProbeFailure::next(failures.get(id), result.clone());
        if failure.retry_at.is_none() {
            failure.prevent_relaunch();
        }
        failures.insert(id.to_owned(), failure);
    }
}

impl RuntimeDiscoverySupervisor {
    pub fn new(timeout_ms: Option<u64>) -> Self {
        Self(Rc::new(State {
            timeout_ms: timeout_ms
                .filter(|t| *t > 0)
                .unwrap_or(DEFAULT_RUNTIME_DISCOVERY_TIMEOUT_MS),
            flights: RefCell::default(),
            failures: RefCell::default(),
            disposed: Cell::new(false),
        }))
    }

    /// A manual refresh bypasses backoff, but still joins any running probe.
    pub fn run(
        &self,
        runtime_id: &str,
        refresh: bool,
        discover: impl FnOnce(CancelSignal) -> LocalBoxFuture<'static, AgentResult<Value>>,
    ) -> SharedTask<AgentResult<Value>> {
        if self.0.disposed.get() {
            return shared(async { Err(AgentError::new("Agent runtime discovery has closed.")) });
        }
        let existing = self.0.flights.borrow().get(runtime_id).cloned();
        if let Some(existing) = existing {
            if existing.native.peek().is_none() || existing.result.peek().is_none() {
                return existing.result.clone();
            }
            // Awaiting a completed probe can resume before the cleanup task gets
            // scheduled. A new operation (especially Refresh after installation)
            // must not reuse that settled observation. A timed-out probe whose
            // native work is still pending remains quarantined above.
            self.0.flights.borrow_mut().remove(runtime_id);
        }
        if !refresh
            && let Some(failure) = self.0.failures.borrow().get(runtime_id)
            && failure.blocked()
        {
            let result = failure.result.clone();
            return shared(async move { result });
        }
        let controller = Canceller::new();
        let signal = controller.signal();
        // A deadline ends observation, not necessarily native work. Retain the
        // flight until native settlement, so Refresh cannot multiply a stuck probe.
        let native = shared(discover(signal.clone()));
        let timeout_ms = self.0.timeout_ms;
        let id = runtime_id.to_string();
        let observed = {
            let native = native.clone();
            let signal = signal.clone();
            let timer_controller = controller.clone();
            let id = id.clone();
            let state = Rc::downgrade(&self.0);
            shared(async move {
                let deadline = async {
                    tokio::time::sleep(Duration::from_millis(timeout_ms)).await;
                    timer_controller.cancel(AgentError::new(format!(
                        "Agent runtime {id} discovery timed out after {timeout_ms} ms."
                    )));
                };
                let result = tokio::select! {
                    result = native => result,
                    reason = signal.cancelled() => Err(reason),
                    _ = deadline => Err(signal.reason().unwrap_or_else(|| AgentError::new("Agent runtime discovery was cancelled."))),
                };
                if let Some(state) = state.upgrade() {
                    state.record(&id, &result);
                }
                result
            })
        };
        let flight = Rc::new(Flight {
            controller,
            result: observed.clone(),
            native: native.clone(),
        });
        self.0
            .flights
            .borrow_mut()
            .insert(id.clone(), flight.clone());
        let state = self.0.clone();
        spawn_local(async move {
            let _ = flight.result.clone().await;
            let _ = native.await;
            let mut flights = state.flights.borrow_mut();
            if flights
                .get(&id)
                .is_some_and(|current| Rc::ptr_eq(current, &flight))
            {
                flights.remove(&id);
            }
        });
        observed
    }

    /// A status check and its authoritative fallback are one attempt. Never
    /// launch a failing handshake again from the cached status during backoff.
    pub(super) fn finish_verification(&self, runtime_id: &str, verified: bool) {
        let mut failures = self.0.failures.borrow_mut();
        if verified {
            failures.remove(runtime_id);
        } else if let Some(failure) = failures.get_mut(runtime_id) {
            failure.prevent_relaunch();
        }
    }

    pub fn dispose(&self) {
        self.0.disposed.set(true);
        self.0.failures.borrow_mut().clear();
        let flights: Vec<Rc<Flight>> = self.0.flights.borrow().values().cloned().collect();
        for flight in flights {
            flight
                .controller
                .cancel(AgentError::new("Agent runtime discovery has closed."));
        }
    }
}
