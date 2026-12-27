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
        Some(ServerSessionState::Running)
    );

    // Approval takes priority over running.
    assert_eq!(
        derive_session_state(
            &json!({"revision": 3, "execution": {"status": "active"}, "interaction": {"approvals": [{"requestId": "a1"}], "questions": []}}),
            None,
            2,
        ),
        Some(ServerSessionState::NeedsApproval)
    );

    // Question takes priority over running.
    assert_eq!(
        derive_session_state(
            &json!({"revision": 4, "execution": {"status": "active"}, "interaction": {"approvals": [], "questions": [{"requestId": "q1"}]}}),
            None,
            3,
        ),
        Some(ServerSessionState::NeedsAnswer)
    );

    // Completed -> Finished.
    assert_eq!(
        derive_session_state(
            &json!({"revision": 5, "execution": {"status": "ended", "nativeOutcome": "completed"}, "interaction": {"approvals": [], "questions": []}}),
            Some("completed"),
            4,
        ),
        Some(ServerSessionState::Finished)
    );

    // Failed -> Failed.
    assert_eq!(
        derive_session_state(
            &json!({"revision": 6, "execution": {"status": "ended", "nativeOutcome": "failed"}, "interaction": {"approvals": [], "questions": []}}),
            Some("failed"),
            5,
        ),
        Some(ServerSessionState::Failed)
    );
}

#[test]
fn session_origin_preserves_the_server_channel_ids_on_the_wire() {
    // Mixed versions must agree without a new status field.
    let mut observation: SessionStatusObservation = serde_json::from_value(json!({
        "session_id": "example",
        "workspace_root": "project",
        "owner_window_id": 0x504f_484f_5354_u64,
        "state": "running",
        "revision": 2,
        "occurred_at": "2026-12-27T00:00:00Z"
    }))
    .unwrap();
    assert!(observation.is_remote_channel());
    for local in [0x504f_4c48_0000_u64, 0x504f_4c48_0001_u64, 1] {
        observation.owner_window_id = local;
        assert!(!observation.is_remote_channel());
    }
}
