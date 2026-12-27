//! Client endpoint for a local PuppyOne Server. The platform adapter owns
//! process launch and profile storage, while the protocol stays in Server Access.
mod command;
mod session_status;
mod status;

use super::control;
pub use super::control::{Events, platform};
pub use command::{FolderUpdate, LocalCommand, Registration};
use serde_json::Value;
pub use session_status::LocalServerStatuses;
pub use status::{LocalServerStatus, SharedFolder};
use std::path::Path;

#[derive(Clone)]
pub struct LocalServer(control::Peer);

impl LocalServer {
    pub async fn connect(
        dir: &Path,
        handler: control::Handler,
        events: Events,
    ) -> Result<Self, String> {
        control::connect(dir, "desktop", handler, events, || {})
            .await
            .map(Self)
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    pub async fn send(&self, command: LocalCommand) -> Result<Value, String> {
        let (method, params) = command.encode();
        self.0.call(method, params).await
    }
}

/// A Server without a protocol number must match this app build exactly.
/// An advertised identity must match the profile that owns the control socket.
pub fn verify_status(
    status: &Value,
    app_version: &str,
    verify_machine: impl FnOnce(uuid::Uuid) -> bool,
) -> Result<(), String> {
    let compatible = match status.get("hostProtocol") {
        Some(v) => v.as_u64() == Some(control::SERVER_PROTOCOL),
        None => status["appVersion"].as_str() == Some(app_version),
    };
    if !compatible {
        return Err("Update PuppyOne to connect to this Server.".to_owned());
    }
    if !status["machineId"].is_null() {
        let id = serde_json::from_value::<uuid::Uuid>(status["machineId"].clone())
            .map_err(|_| "Invalid local Server identity.")?;
        if !verify_machine(id) {
            return Err("Local Server profile changed.".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/server_access/local/mod.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/server_access/local/mod.rs"]
mod integration_tests;
