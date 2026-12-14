//! Coarse-grained session status observations for cross-machine visibility (P4).
//! Re-exported from `po-contracts` so clients do not need to link `po-agent`.
pub use crate::agent::contract::session_status::{
    HostSessionState, SessionStatusObservation, derive_session_state,
};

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
