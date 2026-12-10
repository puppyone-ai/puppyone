//! The engine's coarse session statuses (running, needs approval, finished…,
//! never content), told to the App over the Host's control channel where
//! this build shares folders: the App reports them to the Cloud for the
//! owner's other computers, signing as this device with the person's
//! sign-in it holds.
use crate::agent::host::agent_host::AgentHostHandle;
use crate::workspace::hosts::remote::runtime;
use crate::workspace::hosts::service::HostService;
use serde_json::Value;
use std::sync::Arc;

/// The control event each new status arrives in.
pub const STATUS_EVENT: &str = "sessionStatus";
/// The control method answering every session's current status.
pub const STATUSES_METHOD: &str = "sessionStatuses";

/// Tells connected Apps each status the engine observes, while `host` lives.
pub fn forward(handle: &AgentHostHandle, host: &Arc<HostService>) {
    let mut statuses = handle.subscribe_session_statuses();
    let host = Arc::downgrade(host);
    runtime().spawn(async move {
        while let Some(observation) = statuses.recv().await {
            let Some(host) = host.upgrade() else {
                break;
            };
            if let Ok(event) = serde_json::to_value(&observation) {
                host.publish(STATUS_EVENT, event);
            }
        }
    });
}

/// Every session's current status (from a control call's blocking thread).
pub fn snapshot(handle: &AgentHostHandle) -> Result<Value, String> {
    let statuses = handle.snapshot_session_statuses();
    let observed = match tokio::runtime::Handle::try_current() {
        Ok(current) => current.block_on(statuses),
        Err(_) => runtime().block_on(statuses),
    };
    serde_json::to_value(observed).map_err(|e| e.to_string())
}
