//! Coarse-grained session status observations for cross-machine visibility (P4).
//!
//! Derives `{ running | needs_approval | needs_answer | finished | failed | closed }`
//! strictly from `SessionActor` control commits and store lifecycle — never
//! carrying titles, prompts, or conversation content.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Coarse lifecycle state reported to the Cloud status plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostSessionState {
    Running,
    NeedsApproval,
    NeedsAnswer,
    Finished,
    Failed,
    Closed,
}

impl HostSessionState {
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

/// One opaque session status observation emitted by the engine's
/// `AgentHostHandle` (told to the App over the Host's control channel).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatusObservation {
    pub session_id: String,
    pub workspace_root: String,
    pub owner_window_id: u64,
    pub state: HostSessionState,
    pub revision: u64,
    pub occurred_at: String,
}

/// Derives the coarse [`HostSessionState`] from a `SessionActor` control JSON
/// snapshot (plus optional session `terminal_state`).
///
/// Returns `None` for untouched blank drafts (`revision == 0 && execution == idle && sequence == 0`)
/// so opening an empty tab does not flood other computers until work begins or
/// history is present.
pub fn derive_session_state(
    control: &Value,
    terminal_state: Option<&str>,
    sequence: i64,
) -> Option<HostSessionState> {
    let approvals_non_empty = control["interaction"]["approvals"]
        .as_array()
        .is_some_and(|list| !list.is_empty());
    if approvals_non_empty {
        return Some(HostSessionState::NeedsApproval);
    }

    let questions_non_empty = control["interaction"]["questions"]
        .as_array()
        .is_some_and(|list| !list.is_empty());
    if questions_non_empty {
        return Some(HostSessionState::NeedsAnswer);
    }

    let exec_status = control["execution"]["status"].as_str().unwrap_or("idle");
    if matches!(exec_status, "starting" | "active") {
        return Some(HostSessionState::Running);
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
        Some(HostSessionState::Failed)
    } else {
        Some(HostSessionState::Finished)
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn derives_exact_coarse_states_from_actor_control() {
        // Untouched empty draft is skipped (even after session.ready bumps rev/seq to 1).
        assert_eq!(
            derive_session_state(
                &json!({"revision": 1, "execution": {"status": "idle"}, "interaction": {"approvals": [], "questions": []}}),
                Some("idle"),
                1,
            ),
            None
        );

        // Running.
        assert_eq!(
            derive_session_state(
                &json!({"revision": 2, "execution": {"status": "active"}, "interaction": {"approvals": [], "questions": []}}),
                None,
                1,
            ),
            Some(HostSessionState::Running)
        );

        // Approval takes priority over running.
        assert_eq!(
            derive_session_state(
                &json!({"revision": 3, "execution": {"status": "active"}, "interaction": {"approvals": [{"requestId": "a1"}], "questions": []}}),
                None,
                2,
            ),
            Some(HostSessionState::NeedsApproval)
        );

        // Question takes priority over running.
        assert_eq!(
            derive_session_state(
                &json!({"revision": 4, "execution": {"status": "active"}, "interaction": {"approvals": [], "questions": [{"requestId": "q1"}]}}),
                None,
                3,
            ),
            Some(HostSessionState::NeedsAnswer)
        );

        // Completed -> Finished.
        assert_eq!(
            derive_session_state(
                &json!({"revision": 5, "execution": {"status": "ended", "nativeOutcome": "completed"}, "interaction": {"approvals": [], "questions": []}}),
                Some("completed"),
                4,
            ),
            Some(HostSessionState::Finished)
        );

        // Failed -> Failed.
        assert_eq!(
            derive_session_state(
                &json!({"revision": 6, "execution": {"status": "ended", "nativeOutcome": "failed"}, "interaction": {"approvals": [], "questions": []}}),
                Some("failed"),
                5,
            ),
            Some(HostSessionState::Failed)
        );
    }
}
