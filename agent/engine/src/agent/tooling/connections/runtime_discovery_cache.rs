//! `connections/runtime-discovery-cache.mjs`: a bounded, refreshable and
//! single-flight cache for one runtime discovery.
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtime::agent_runtime_registry::RuntimeDiscovery;
use crate::agent::runtime::tasks::{CancelSignal, SharedTask, shared};
use crate::clock;
use futures_util::future::LocalBoxFuture;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// `runtimeDiscoveryCachePolicy`.
pub mod policy {
    pub const POSITIVE_TTL_MS: i64 = 5 * 60_000;
    pub const TRANSIENT_TTL_MS: i64 = 5_000;
}

const TRANSIENT_CODES: &[&str] = &[
    "AUTHENTICATION_PROBE_FAILED",
    "AUTHENTICATION_PROBE_CRASHED",
    "AUTHENTICATION_PROBE_TIMED_OUT",
    "AUTHENTICATION_STATUS_UNKNOWN",
    "RUNTIME_DISCOVERY_FAILED",
    "RUNTIME_INSPECTION_FAILED",
    "PROTOCOL_PROBE_FAILED",
];

/// `load({ signal })`.
pub type DiscoveryLoad = Rc<dyn Fn(CancelSignal) -> LocalBoxFuture<'static, AgentResult<Value>>>;

/// `createCachedRuntimeDiscovery(load, { now, positiveTtlMs, transientTtlMs })` options.
#[derive(Clone)]
pub struct CacheOptions {
    pub now: Rc<dyn Fn() -> i64>,
    pub positive_ttl_ms: i64,
    pub transient_ttl_ms: i64,
}

impl Default for CacheOptions {
    fn default() -> Self {
        Self {
            now: Rc::new(clock::now_ms),
            positive_ttl_ms: policy::POSITIVE_TTL_MS,
            transient_ttl_ms: policy::TRANSIENT_TTL_MS,
        }
    }
}

struct Cached {
    generation: u64,
    expires_at: i64,
    value: Value,
}

#[derive(Default)]
struct State {
    generation: u64,
    cached: Option<Cached>,
    in_flight: Option<(u64, u64, SharedTask<AgentResult<Value>>)>,
    next_flight: u64,
}

/// `createCachedRuntimeDiscovery(load, options)`.
pub struct CachedRuntimeDiscovery {
    load: DiscoveryLoad,
    options: CacheOptions,
    state: Rc<RefCell<State>>,
}

impl CachedRuntimeDiscovery {
    pub fn new(load: DiscoveryLoad, options: Option<CacheOptions>) -> Self {
        Self {
            load,
            options: options.unwrap_or_default(),
            state: Rc::default(),
        }
    }
}

pub(crate) fn is_transient(value: &Value) -> bool {
    let code = value.get("code").and_then(Value::as_str);
    code.is_some_and(|code| TRANSIENT_CODES.contains(&code))
        || (value.get("status").and_then(Value::as_str) == Some("error")
            && code != Some("RUNTIME_NOT_INSTALLED"))
}

impl RuntimeDiscovery for CachedRuntimeDiscovery {
    fn discover(
        &self,
        refresh: bool,
        signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let (load, options, state) = (self.load.clone(), self.options.clone(), self.state.clone());
        Box::pin(async move {
            signal.check()?;
            enum Next {
                Cached(Value),
                Join(SharedTask<AgentResult<Value>>),
                Lead(u64, u64, SharedTask<AgentResult<Value>>),
            }
            let next = {
                let mut current = state.borrow_mut();
                if refresh {
                    current.generation += 1;
                    current.cached = None;
                    current.in_flight = None;
                }
                let generation = current.generation;
                let fresh = current
                    .cached
                    .as_ref()
                    .filter(|c| c.generation == generation && c.expires_at > (options.now)())
                    .map(|cached| cached.value.clone());
                let joined = current
                    .in_flight
                    .as_ref()
                    .filter(|(flight_generation, _, _)| *flight_generation == generation)
                    .map(|(_, _, task)| task.clone());
                match (fresh, joined) {
                    (Some(value), _) => Next::Cached(value),
                    (None, Some(task)) => Next::Join(task),
                    (None, None) => {
                        current.next_flight += 1;
                        let id = current.next_flight;
                        let first = signal.clone();
                        let task = shared(async move {
                            first.check()?;
                            load(first).await
                        });
                        current.in_flight = Some((generation, id, task.clone()));
                        Next::Lead(generation, id, task)
                    }
                }
            };
            let (request_generation, id, task) = match next {
                Next::Cached(value) => return Ok(value),
                Next::Join(task) => return task.await,
                Next::Lead(generation, id, task) => (generation, id, task),
            };
            let result = task.await;
            {
                let mut current = state.borrow_mut();
                if current
                    .in_flight
                    .as_ref()
                    .is_some_and(|(generation, flight, _)| {
                        *generation == request_generation && *flight == id
                    })
                {
                    current.in_flight = None;
                }
            }
            let value = result?;
            signal.check()?;
            let mut current = state.borrow_mut();
            if current.generation == request_generation {
                let ttl = if is_transient(&value) {
                    options.transient_ttl_ms
                } else {
                    options.positive_ttl_ms
                };
                current.cached = Some(Cached {
                    generation: request_generation,
                    expires_at: (options.now)() + ttl.max(1),
                    value: value.clone(),
                });
            }
            Ok(value)
        })
    }
}

/// `tests/unit/agent/runtimes/discovery/electron.runtime-discovery-cache.test.mjs`.
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_agent/tooling/connections/runtime_discovery_cache.rs"]
mod unit_tests;
