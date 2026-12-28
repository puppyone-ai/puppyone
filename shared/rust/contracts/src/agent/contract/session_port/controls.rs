//! Session controls, binding modes, slash commands, and close-policy contracts
//! for Channel 1 (`AgentSessionPort`).
use serde::{Deserialize, Serialize};

/// Tab-close safety policy advertised by a machine's Channel 1 backend so
/// `UnifiedChatItem::close_decision` stays strictly capability-driven.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionClosePolicy {
    /// Tab may always close immediately (server/remote run continues untouched).
    #[default]
    AlwaysAllow,
    /// Closing is blocked while an unconfirmed submission receipt is in flight
    /// (Cloud Hosted durable admission).
    BlockWhileUnconfirmed,
    /// Closing asks for user confirmation while a turn is actively running
    /// (Local CLI and Cloud Personal BYO streaming turns).
    ConfirmWhileRunning,
}

/// Explicit session ownership binding mode for a chat tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SessionBindingMode {
    #[default]
    Unbound,
    BoundNew {
        runtime_id: String,
    },
    /// History is being verified. The saved hint is for presentation and
    /// comparison only; no turn may be sent until the Server has answered.
    Restoring {
        session_id: String,
        expected_runtime_id: Option<String>,
    },
    BoundSaved {
        session_id: String,
        runtime_id: String,
    },
}

impl SessionBindingMode {
    pub fn is_locked(&self) -> bool {
        !matches!(self, Self::Unbound)
    }

    pub fn runtime_id(&self) -> Option<&str> {
        match self {
            Self::Unbound => None,
            Self::Restoring {
                expected_runtime_id,
                ..
            } => expected_runtime_id.as_deref(),
            Self::BoundNew { runtime_id } | Self::BoundSaved { runtime_id, .. } => {
                Some(runtime_id.as_str())
            }
        }
    }

    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::Restoring { session_id, .. } | Self::BoundSaved { session_id, .. } => {
                Some(session_id.as_str())
            }
            _ => None,
        }
    }
}

/// Session-level parameter control kind surfaced in the unified composer picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionControlKind {
    Model,
    Effort,
    Mode,
}

/// One selectable option in a [`SessionControlSpec`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionControlChoice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub unavailable: bool,
}

/// One advertised control (Model / Reasoning Effort / Mode) for the current session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControlSpec {
    pub kind: SessionControlKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    #[serde(default)]
    pub options: Vec<SessionControlChoice>,
}

/// Slash command advertised by a runtime for the unified composer autocomplete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlashCommandSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Route selection patch persisted when a user picks a model / effort / mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionRouteSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}
