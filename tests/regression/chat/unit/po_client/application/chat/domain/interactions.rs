use super::*;
use crate::agent::contract::dto::Turn;
use crate::application::chat::session::{ActivityRow, SessionProgress, UnifiedSessionState};

fn approval(id: &str, turn: &str) -> Arc<Approval> {
    Arc::new(Approval {
        request_id: id.into(),
        turn_id: turn.into(),
        ..Approval::default()
    })
}

fn display() -> AgentProjection {
    let mut display = AgentProjection::default();
    display.running_turn_id = Some("t0".into());
    display.turns = [("t0", "running"), ("t1", "queued")]
        .into_iter()
        .map(|(id, status)| {
            Arc::new(Turn {
                id: id.into(),
                status: status.into(),
                ..Turn::default()
            })
        })
        .collect();
    display.approvals = vec![
        approval("stale", "old"),
        approval("a", "t0"),
        approval("b", "t0"),
    ];
    display
}

#[test]
fn approvals_follow_the_active_turn_and_keep_the_order_of_its_requests() {
    let mut display = display();
    display.approvals.push(approval("queued", "t1"));
    let requests = Interactions::from_display(&display, None);
    assert_eq!(
        requests
            .approvals
            .iter()
            .map(|a| a.request_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(requests.approval_for("t0", "stale", "accept").is_none());
    assert!(requests.approval_for("t0", "b", "decline").is_some());
    assert!(requests.approval_for("t0", "queued", "decline").is_none());
    assert!(Interactions::from_display(&display, Some("new")).is_empty());
}

#[test]
fn an_unnamed_legacy_request_needs_an_unambiguous_turn() {
    let mut display = display();
    display.approvals = vec![approval("legacy", "")];
    assert_eq!(
        Interactions::from_display(&display, None).approvals[0].turn_id,
        "t0"
    );
    assert!(Interactions::from_display(&display, Some("new")).is_empty());
    display.running_turn_id = None;
    Arc::make_mut(&mut display.turns[1]).status = "running".into();
    assert!(Interactions::from_display(&display, None).is_empty());
}

#[test]
fn a_stale_or_unavailable_decision_cannot_be_dispatched() {
    let mut display = display();
    let snapshot = Interactions::from_display(&display, None);
    assert!(snapshot.approval_for("t0", "a", "accept").is_some());
    assert!(
        snapshot
            .approval_for("t0", "a", "acceptForSession")
            .is_none()
    );
    assert!(snapshot.approval_for("old", "a", "decline").is_none());
    assert!(snapshot.approval_for("t0", "a", "unknown").is_none());
    Arc::make_mut(&mut display.approvals[1]).available_decisions = vec!["decline".into()];
    let limited = Interactions::from_display(&display, None);
    assert!(limited.approval_for("t0", "a", "accept").is_none());
    assert!(limited.approval_for("t0", "a", "decline").is_some());
    for status in [
        "queued",
        "dispatching",
        "accepted",
        "outcome-unknown",
        "future",
    ] {
        Arc::make_mut(&mut display.approvals[1]).reply_status = Some(status.into());
        let current = Interactions::from_display(&display, None);
        assert!(current.approval_for("t0", "a", "decline").is_none());
        assert!(current.approval_for("t0", "b", "accept").is_some());
    }
}

#[test]
fn only_a_capable_current_session_can_reply() {
    let mut display = display();
    display.questions = vec![Arc::new(Question {
        request_id: "q".into(),
        turn_id: "t0".into(),
        ..Question::default()
    })];
    let mut state = UnifiedSessionState {
        is_waiting_approval: true,
        is_waiting_question: true,
        is_running: true,
        owner_user_id: Some("other".into()),
        current_user_id: Some("me".into()),
        session_id: Some("session".into()),
        ..Default::default()
    };
    state.capabilities.supports_approvals = false;
    state.capabilities.supports_questions = false;
    assert!(state.interactions(&display).is_empty());
    state.capabilities.supports_approvals = true;
    state.capabilities.supports_questions = true;
    state.capabilities.collaboration.takeover = false;
    assert!(
        state
            .interactions(&display)
            .approval_for("t0", "a", "accept")
            .is_some()
    );
    assert!(
        state
            .interactions(&display)
            .question_for("t0", "q")
            .is_some()
    );
    assert!(
        state
            .interactions(&display)
            .question_for("old", "q")
            .is_none()
    );
    state.capabilities.collaboration.takeover = true;
    assert!(state.interactions(&display).is_empty());
    state.current_user_id = state.owner_user_id.clone();
    state.resolving = true;
    assert!(
        state
            .interactions(&display)
            .question_for("t0", "q")
            .is_none()
    );
    assert!(
        !state
            .interactions(&display)
            .approval_for("t0", "a", "accept")
            .is_some()
    );
    state.stopping = true;
    assert!(state.interactions(&display).is_empty());
}

#[test]
fn terminal_or_queued_rows_never_own_requests_even_with_a_stale_cursor() {
    use super::super::session_activity::SessionActivity;
    for status in ["queued", "failed", "completed", "outcome-unknown"] {
        let mut display = display();
        Arc::make_mut(&mut display.turns[0]).status = status.into();
        assert!(
            Interactions::from_display(&display, None).is_empty(),
            "{status}"
        );
        assert!(
            !SessionActivity::resolve(&Default::default(), &display).approval,
            "{status}"
        );
    }
}

#[test]
fn the_first_pending_reply_does_not_hide_a_second_actionable_request() {
    let mut display = display();
    Arc::make_mut(&mut display.approvals[1]).reply_status = Some("dispatching".into());
    Arc::make_mut(&mut display.approvals[2]).available_decisions = vec!["cancel".into()];
    let current = Interactions::from_display(&display, None);
    let b = current.primary_approval().unwrap();
    assert_eq!(b.request_id, "b");
    assert_eq!(negative_decision(b), Some("cancel"));
    assert!(current.approval_for("t0", "b", "decline").is_none());
    assert!(current.approval_for("t0", "b", "cancel").is_some());
}

#[test]
fn compact_activity_uses_the_current_turn_or_submission_and_never_guesses_from_order() {
    let mut display = display();
    let mut state = UnifiedSessionState {
        is_running: true,
        ..Default::default()
    };
    state.capabilities.supports_approvals = true;
    // A display can lead the session status. Until the flag arrives the
    // activity belongs to t0 but the approval is not yet actionable.
    assert_eq!(
        state.presentation(&display).progress,
        SessionProgress::Working
    );
    assert_eq!(
        state.presentation(&display).activity,
        Some(ActivityRow::Turn("t0"))
    );
    state.is_waiting_approval = true;
    let presentation = state.presentation(&display);
    assert_eq!(presentation.progress, SessionProgress::Approval);
    assert_eq!(presentation.activity, Some(ActivityRow::Turn("t0")));
    assert_eq!(presentation.running_turn_id, Some("t0"));

    state.is_waiting_approval = false;
    display.approvals.clear();
    display.turns.reverse();
    // Disconnected legacy streams may briefly list more than one running row.
    display.running_turn_id = None;
    Arc::make_mut(&mut display.turns[0]).status = "running".into();
    assert_eq!(state.presentation(&display).activity, None);
    assert_eq!(state.presentation(&display).running_turn_id, None);

    state.active_run_id = Some("t1".into());
    assert_eq!(
        state.presentation(&display).activity,
        Some(ActivityRow::Turn("t1"))
    );
    state.pending_request_id = Some("next".into());
    state.pending_prompt = Some("Continue".into());
    assert_eq!(
        state.presentation(&display).activity,
        Some(ActivityRow::Turn("t1"))
    );
    state.is_running = false;
    assert_eq!(
        state.presentation(&display).activity,
        Some(ActivityRow::Outgoing)
    );
}
