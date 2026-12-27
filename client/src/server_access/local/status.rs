//! Decode status from current and older Servers. Treat absent grants as unavailable.
use crate::server_access::{
    access::{Execution, FolderAccess},
    identity::Owner,
    protocol::Capability,
};
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

/// A folder this computer shares, as the local Server reports it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedFolder {
    pub folder_id: String,
    pub name: String,
    pub writable: bool,
    pub root_path: PathBuf,
    /// Verified by this Server's registry. Older Servers fail closed.
    #[serde(default)]
    pub personal_home: bool,
    #[serde(default)]
    pub execution: Execution,
}
/// `ComputerSharingStatus`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerStatus {
    pub screen_mode: Option<String>,
    pub device_exec: Option<bool>,
    #[serde(default)]
    pub screen_viewing: bool,
    /// Live inbound tunnels. A connection alone does not imply file activity.
    #[serde(default)]
    pub tunnels: usize,
    #[serde(default)]
    pub state: String,
    pub device_id: Option<String>,
    #[serde(default)]
    pub paused: bool,
    /// Presence is independent of active path sharing.
    pub registered: Option<Owner>,
    pub active: Option<Owner>,
    pub previous_registration: Option<Owner>,
    pub machine_id: Option<uuid::Uuid>,
    pub reconnect_account: Option<String>,
    pub sandbox: Option<String>,
    #[serde(default)]
    pub personal_owner: bool,
    #[serde(default)]
    pub home_pending: bool,
    pub deployment: Option<String>,
    #[serde(default)]
    pub supported: Option<FolderAccess>,
    #[serde(default)]
    pub folders: Vec<SharedFolder>,
    /// Terminals and Agents other computers run here now.
    #[serde(default)]
    pub running: Vec<Value>,
}

impl LocalServerStatus {
    /// A local Server advertises its own authority. No field from GET /hosts
    /// can make a different account, an old Server or a cloud VM personal.
    pub fn owner_paths(&self) -> bool {
        self.personal_owner
            && self
                .supported
                .is_some_and(|access| access.allows(Capability::Agent))
    }

    pub fn owner_matches(&self, api: &str, user: &str) -> bool {
        self.owner_paths()
            && !self.paused
            && self.deployment.as_deref() == Some(api.trim_end_matches('/'))
            && self.active.as_ref().is_some_and(|owner| {
                !user.is_empty() && owner.account_id == user && !owner.device_id.is_empty()
            })
    }

    /// Older Servers only reported the sandbox. Unknown sandbox names must
    /// never enable guest programs.
    pub fn access(&self) -> FolderAccess {
        self.supported.unwrap_or_else(|| {
            let sandbox = matches!(self.sandbox.as_deref(), Some("seatbelt" | "bubblewrap"));
            FolderAccess::personal(true, sandbox)
        })
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/server_access/local/status.rs"]
mod unit_tests;
