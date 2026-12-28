//! The model-connection authority a Server hands the runtimes that lease
//! model access from it (today the Built-in Agent).
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use futures_util::future::LocalBoxFuture;
use serde_json::Value;

/// The model-connection authority the Built-in Agent leases from.
pub trait ModelConnectionPort {
    /// `port.read()`: the connections snapshot.
    fn read(&self) -> LocalBoxFuture<'static, AgentResult<Value>>;
    /// `port.acquire(route)`: `{ leaseId, configuration }`.
    fn acquire(&self, _route: Option<String>) -> LocalBoxFuture<'static, AgentResult<Value>> {
        Box::pin(async { Err(connection_error("AUTHORITY_REQUIRED")) })
    }
    /// `port.validate(leaseId, route)`.
    fn validate(
        &self,
        _lease_id: String,
        _route: Option<String>,
    ) -> LocalBoxFuture<'static, AgentResult<()>> {
        Box::pin(async { Err(connection_error("AUTHORITY_REQUIRED")) })
    }
    /// `port.release(leaseId)`.
    fn release(&self, _lease_id: String) -> LocalBoxFuture<'static, AgentResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// `connectionError(code)`: a model-connection failure the window reads by
/// its code.
pub fn connection_error(code: &str) -> AgentError {
    AgentError::coded(code, format!("Model connection: {code}"))
}
