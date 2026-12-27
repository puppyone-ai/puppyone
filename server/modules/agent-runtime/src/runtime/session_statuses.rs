//! The engine's coarse session statuses (running, needs approval, finished…,
//! never content), told to the App over the Server's control channel where
//! this build shares folders: the App reports them to the Cloud for the
//! owner's other computers, signing as this device with the person's
//! sign-in it holds.
use crate::agent::bootstrap::engine::AgentEngineHandle;
use po_server_runtime::relay::runtime;
use po_server_runtime::service::ServerService;
use serde_json::Value;
use std::sync::Arc;

pub use crate::agent::contract::session_status::{STATUS_EVENT, STATUSES_METHOD};

/// Tells connected Apps each status the engine observes, while `host` lives.
pub fn forward(handle: &AgentEngineHandle, server: &Arc<ServerService>) {
    let mut statuses = handle.subscribe_session_statuses();
    let server = Arc::downgrade(server);
    runtime().spawn(async move {
        while let Some(observation) = statuses.recv().await {
            let Some(server) = server.upgrade() else {
                break;
            };
            if let Ok(event) = serde_json::to_value(&observation) {
                server.publish(STATUS_EVENT, event);
            }
        }
    });
}

/// Every session's current status (from a control call's blocking thread).
pub fn snapshot(handle: &AgentEngineHandle) -> Result<Value, String> {
    let statuses = handle.snapshot_session_statuses();
    let observed = match tokio::runtime::Handle::try_current() {
        Ok(current) => current.block_on(statuses),
        Err(_) => runtime().block_on(statuses),
    }
    .ok_or_else(|| "agent_unavailable".to_owned())?;
    serde_json::to_value(observed).map_err(|e| e.to_string())
}
