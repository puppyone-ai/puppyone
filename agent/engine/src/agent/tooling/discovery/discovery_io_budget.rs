//! `platform/common/discovery-io-budget.mjs`: installation file-system
//! checks run off the engine thread (libuv's pool in the product) under one
//! shared budget. A timed-out request still occupies a slot until it really
//! ends.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::tasks::CancelSignal;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// `discoveryIoPolicy`.
pub mod policy {
    pub const MAX_PENDING_TASKS: usize = 16;
    pub const TIMEOUT_MS: u64 = 1_500;
}

static PENDING_TASKS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_agent/tooling/discovery/discovery_io_budget_tests.rs"]
mod integration_tests;

// A timed-out/cancelled caller does not own the slot. The blocking task keeps
// it until it exits, including unwinding or being dropped before dispatch.
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        PENDING_TASKS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn io_error(code: &str) -> AgentError {
    AgentError::coded(code, "Installation filesystem check is incomplete.")
}

/// `runDiscoveryIo(task, { signal, timeoutMs })`.
pub async fn run_discovery_io<T: Send + 'static>(
    task: impl FnOnce() -> AgentResult<T> + Send + 'static,
    signal: Option<&CancelSignal>,
    timeout_ms: Option<u64>,
) -> AgentResult<T> {
    if let Some(signal) = signal {
        signal.check()?;
    }
    let admitted = PENDING_TASKS.fetch_update(Ordering::AcqRel, Ordering::Acquire, |pending| {
        (pending < policy::MAX_PENDING_TASKS).then_some(pending + 1)
    });
    if admitted.is_err() {
        return Err(io_error("filesystem-busy"));
    }
    let permit = Permit;
    let work = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        task()
    });
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(policy::TIMEOUT_MS));
    let cancelled = async {
        match signal {
            Some(signal) => signal.cancelled().await,
            None => futures_util::future::pending().await,
        }
    };
    tokio::select! {
        result = work => result.unwrap_or_else(|error| Err(AgentError::new(error.to_string()))),
        _ = tokio::time::sleep(timeout) => Err(io_error("filesystem-timeout")),
        reason = cancelled => Err(reason),
    }
}
