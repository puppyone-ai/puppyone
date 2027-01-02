//! The local IPC vocabulary is defined here. Neither GPUI nor its settings
//! views build wire messages or select an arbitrary Server method.
use super::super::{access::Execution, control, identity::Owner};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderUpdate {
    #[serde(flatten)]
    pub owner: Owner,
    pub folder_id: String,
    pub name: String,
    pub writable: bool,
    #[serde(flatten)]
    pub execution: Execution,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    pub account_id: String,
    pub generation: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub enum LocalCommand {
    Status,
    SessionStatuses,
    Shutdown,
    StopSharing,
    ModelsChanged,
    Configure(String),
    EnsurePresence(Registration),
    Reconnect(Registration),
    RegisterIdentity(String),
    AppAccess {
        session: Registration,
        device: String,
        revision: u64,
        edit: po_contracts::apps::access::Edit,
    },
    ChangeAttachment {
        session: Registration,
        change: po_contracts::attached_devices::AttachmentChange,
    },
    RegisterFolder {
        device_id: String,
        root: PathBuf,
        name: String,
        writable: bool,
    },
    Connect(Owner),
    RemoveFolder {
        device_id: String,
        folder_id: String,
    },
    EnableOwnerPath(FolderUpdate),
    SetAccess(FolderUpdate),
    SetExecution(FolderUpdate),
    ScreenAccess(&'static str),
    SetComputerExecution(bool),
    Pause(bool),
}

impl LocalCommand {
    pub(super) fn encode(self) -> (&'static str, Value) {
        match self {
            Self::Status => ("status", json!({})),
            Self::SessionStatuses => (
                po_contracts::agent::contract::session_status::STATUSES_METHOD,
                json!({}),
            ),
            Self::Shutdown => ("shutdown", json!({})),
            Self::StopSharing => ("stopSharing", json!({})),
            Self::ModelsChanged => ("modelConnectionsChanged", json!({})),
            Self::Configure(api) => ("configure", json!({"apiBase":api})),
            Self::EnsurePresence(registration) => {
                let mut params = json!(registration);
                params["personalHome"] = Value::Bool(true);
                ("ensurePresence", params)
            }
            Self::Reconnect(registration) => ("reconnect", json!(registration)),
            Self::RegisterIdentity(name) => (
                "identityRegister",
                json!({"name":name,"platform":control::platform()}),
            ),
            Self::AppAccess {
                session,
                device,
                revision,
                edit,
            } => (
                "appAccess",
                json!({"accountId":session.account_id,"generation":session.generation,"device":device,"revision":revision,"edit":edit}),
            ),
            Self::ChangeAttachment { session, change } => (
                "changeAttachment",
                json!({"accountId":session.account_id, "generation":session.generation, "change":change}),
            ),
            Self::RegisterFolder {
                device_id,
                root,
                name,
                writable,
            } => (
                "registryRegister",
                json!({"deviceId":device_id, "rootPath":root, "name":name, "writable":writable}),
            ),
            Self::Connect(owner) => ("connect", json!(owner)),
            Self::RemoveFolder {
                device_id,
                folder_id,
            } => (
                "registryRemove",
                json!({"deviceId":device_id,"folderId":folder_id}),
            ),
            Self::EnableOwnerPath(update) => ("registryEnableOwnerPath", json!(update)),
            Self::SetAccess(update) => ("registrySetAccess", json!(update)),
            Self::SetExecution(update) => ("registrySetExecution", json!(update)),
            Self::ScreenAccess(mode) => ("setScreenAccess", json!({"mode":mode})),
            Self::SetComputerExecution(enabled) => ("setDeviceExec", json!({"enabled":enabled})),
            Self::Pause(paused) => ("setPaused", json!({"paused":paused})),
        }
    }
}
