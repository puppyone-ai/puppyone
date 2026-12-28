//! Coarse-grained session status contract shared between PuppyOne Server and
//! desktop/mobile clients (P4 cross-machine visibility).
//!
//! Derives `{ running | needs_approval | needs_answer | finished | failed | closed }`
//! strictly from control commits and store lifecycle — never carrying titles,
//! prompts, or conversation content.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Control event name carrying each [`SessionStatusObservation`] from Server to App.
pub const STATUS_EVENT: &str = "sessionStatus";
/// Control method returning every session's current status snapshot.
pub const STATUSES_METHOD: &str = "sessionStatuses";
/// Virtual window ID used by the Server's remote Channel 1 proxy when operating
/// on the Server's engine so locally-vs-remotely initiated sessions are distinct.
pub const REMOTE_CHANNEL_WINDOW_ID: u64 = 0x504f_484f_5354;

/// Coarse lifecycle state reported to the Cloud status plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerSessionState {
    Running,
    NeedsApproval,
    NeedsAnswer,
    Finished,
    Failed,
    Closed,
}

impl ServerSessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::NeedsApproval => "needs_approval",
            Self::NeedsAnswer => "needs_answer",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Closed => "closed",
        }
    }
}

/// One opaque session status observation emitted by a PuppyOne Server (told to
/// the App over the Server's control channel).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatusObservation {
    pub session_id: String,
    pub workspace_root: String,
    pub owner_window_id: u64,
    pub state: ServerSessionState,
    pub revision: u64,
    pub occurred_at: String,
}

impl SessionStatusObservation {
    /// The Server's remote Channel 1 endpoint owns this session. This says
    /// nothing about which external device originally opened it.
    pub fn is_remote_channel(&self) -> bool {
        self.owner_window_id == REMOTE_CHANNEL_WINDOW_ID
    }
}

/// Derives the coarse [`ServerSessionState`] from a `SessionActor` control JSON
/// snapshot (plus optional session `terminal_state`).
///
/// Returns `None` for untouched blank drafts (`revision == 0 && execution == idle && sequence == 0`)
/// so opening an empty tab does not flood other computers until work begins or
/// history is present.
pub fn derive_session_state(
    control: &Value,
    terminal_state: Option<&str>,
    sequence: i64,
) -> Option<ServerSessionState> {
    let approvals_non_empty = control["interaction"]["approvals"]
        .as_array()
        .is_some_and(|list| !list.is_empty());
    if approvals_non_empty {
        return Some(ServerSessionState::NeedsApproval);
    }

    let questions_non_empty = control["interaction"]["questions"]
        .as_array()
        .is_some_and(|list| !list.is_empty());
    if questions_non_empty {
        return Some(ServerSessionState::NeedsAnswer);
    }

    let exec_status = control["execution"]["status"].as_str().unwrap_or("idle");
    if matches!(exec_status, "starting" | "active") {
        return Some(ServerSessionState::Running);
    }

    let native_outcome = control["execution"]["nativeOutcome"].as_str();
    let revision = control["revision"].as_i64().unwrap_or(0);
    if exec_status == "idle"
        && native_outcome.is_none()
        && matches!(terminal_state, None | Some("" | "idle" | "ready"))
    {
        return None;
    }
    if revision <= 0 && sequence <= 0 && exec_status == "idle" {
        return None;
    }
    let failed = exec_status == "outcome-unknown"
        || matches!(native_outcome, Some("failed" | "error" | "outcome-unknown"))
        || matches!(
            terminal_state,
            Some("failed" | "error" | "outcome-unknown" | "provider-exited")
        );
    if failed {
        Some(ServerSessionState::Failed)
    } else {
        Some(ServerSessionState::Finished)
    }
}
