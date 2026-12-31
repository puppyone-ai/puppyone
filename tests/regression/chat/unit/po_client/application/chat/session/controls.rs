use super::*;

fn session() -> UnifiedSessionState {
    let mut state = UnifiedSessionState {
        session_id: Some("s".into()),
        active_run_id: Some("t".into()),
        is_waiting_approval: true,
        is_waiting_question: true,
        is_running: true,
        ..Default::default()
    };
    state.capabilities.supports_approvals = true;
    state.capabilities.supports_questions = true;
    state
}

#[test]
fn receipts_wait_for_their_own_display_and_never_mutate_the_shared_projection() {
    for unknown in [false, true] {
        let mut display = AgentProjection::default();
        display.approvals = ["first", "second"]
            .map(|id| {
                Arc::new(Approval {
                    request_id: id.into(),
                    turn_id: "t".into(),
                    ..Default::default()
                })
            })
            .to_vec();
        let key = ControlTarget::Approval(display.approvals[0].as_ref().into());
        let mut controls = ControlFeedback::default();
        assert!(controls.begin(&key));
        assert!(!controls.begin(&key));
        controls.finish(
            key.clone(),
            unknown.then(|| SessionPortError::outcome_unknown("lost")),
        );
        let mut state = session();
        controls.apply(&mut state, &display);
        let current = state.interactions(&display);
        assert!(current.approval_for("t", "first", "accept").is_none());
        assert_eq!(current.primary_approval().unwrap().request_id, "second");
        assert_eq!(state.error.is_some(), unknown);
        assert!(display.approvals[0].reply_status.is_none());
        assert!(!controls.begin(&key));
        // A definite refusal in the display enables a user-initiated reply.
        Arc::make_mut(&mut display.approvals[0]).reply_status = Some("rejected".into());
        let mut state = session();
        controls.apply(&mut state, &display);
        assert!(state.error.is_none());
        assert!(
            state
                .interactions(&display)
                .approval_for("t", "first", "accept")
                .is_some()
        );
    }
}

#[test]
fn a_late_question_receipt_cannot_close_a_replacement_with_the_same_request_id() {
    let mut display = AgentProjection::default();
    display.questions.push(Arc::new(Question {
        request_id: "q".into(),
        turn_id: "t".into(),
        sequence: 1,
        ..Default::default()
    }));
    let key = ControlTarget::Question(display.questions[0].as_ref().into());
    let mut controls = ControlFeedback::default();
    assert!(controls.begin(&key));
    Arc::make_mut(&mut display.questions[0]).sequence = 2;
    controls.apply(&mut session(), &display);
    controls.finish(key, Some(SessionPortError::outcome_unknown("lost")));
    let mut state = session();
    controls.apply(&mut state, &display);
    assert!(state.error.is_none());
    assert!(
        state
            .interactions(&display)
            .question_for("t", "q")
            .is_some()
    );
}

#[test]
fn callbacks_require_the_original_issue_and_reply_status_even_if_ids_are_reused() {
    let mut approval = Approval {
        turn_id: "t".into(),
        request_id: "call".into(),
        sequence: 9,
        ..Default::default()
    };
    let seen = ReplyTarget::from(&approval);
    assert!(seen.matches_approval(&approval));
    approval.reply_status = Some("rejected".into());
    assert!(!seen.matches_approval(&approval));
    approval.reply_status = None;
    approval.sequence = 10;
    assert!(!seen.matches_approval(&approval));
    let mut question = Question {
        turn_id: "t".into(),
        request_id: "ask".into(),
        sequence: 2,
        ..Default::default()
    };
    let seen = ReplyTarget::from(&question);
    assert!(seen.matches_question(&question));
    question.sequence = 3;
    assert!(!seen.matches_question(&question));
}
