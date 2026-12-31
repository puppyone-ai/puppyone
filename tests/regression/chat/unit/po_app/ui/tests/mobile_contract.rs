//! Feed Desktop and the phone bridge the same wire display. Desktop mounts
//! one row per part, while the phone mounts one row per turn.
use crate::agent::contract::display_types::AgentDisplay;
use crate::agent::contract::dto::AgentProjection;
use crate::features::chat_session::ChatPolicy;
use crate::features::chat_session::domain::interactions::{negative_decision, offers_decision};
use crate::features::chat_session::domain::transcript_rows::{
    PendingTranscriptSubmission, build_agent_timeline,
};
use crate::features::chat_session::presentation::{agent_state, chat_view};
use crate::features::chat_session::session::UnifiedSessionState;
use crate::features::chat_session::ui::docks::DocksInput;
use serde_json::{Value, json};

#[test]
fn current_request_and_second_submission_survive_a_queued_turn_on_desktop() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../fixtures/mobile-chat.json")).unwrap();
    let source = AgentDisplay::from_value(&fixture["display"]).unwrap();
    let display = AgentProjection::project(&source, None).unwrap();
    let pending = &fixture["pending"];
    let mut session = UnifiedSessionState {
        active_run_id: display.running_turn_id.clone(),
        is_running: true,
        is_waiting_approval: true,
        pending_request_id: Some(pending["id"].as_str().unwrap().into()),
        pending_prompt: Some(pending["prompt"].as_str().unwrap().into()),
        ..Default::default()
    };
    session.capabilities.supports_approvals = true;
    let policy = ChatPolicy {
        hidden_runtime_ids: &[],
        presented: true,
        pending_connection_model: None,
        compute: None,
        payments: false,
        compute_access_prompt: false,
        routing: &Default::default(),
    };
    let agent = agent_state(&session, || display.clone());
    let view = chat_view(&session, &agent, &policy, true);
    let dock = DocksInput::of(&view);
    assert_eq!(dock.approvals.len(), 1);
    let request = &dock.approvals[0];
    let expected = &fixture["approval"];
    assert_eq!(expected["turnId"], request.turn_id);
    assert_eq!(expected["title"], request.title);
    assert_eq!(expected["canAllowOnce"], offers_decision(request, "accept"));
    assert_eq!(
        expected["canAllowAlways"],
        offers_decision(request, "acceptForSession")
    );
    assert_eq!(expected["canDeny"], negative_decision(request).is_some());
    assert_eq!(expected["resolving"], dock.approval_resolving);
    let pending = PendingTranscriptSubmission {
        id: session.pending_request_id.clone().unwrap(),
        prompt: session.pending_prompt.clone().unwrap(),
        references: vec![],
        prompt_mentions: vec![],
    };
    let timeline = build_agent_timeline(&display, 32., Some(&pending));
    let rows: Vec<_> = timeline
        .rows
        .iter()
        .map(|row| {
            let part = &timeline.parts[&row.part_id];
            json!([part.submission_id, part.text])
        })
        .collect();
    assert_eq!(
        rows,
        [
            json!(["first-0", fixture["turns"][0]["prompt"]]),
            json!(["first-1", fixture["turns"][1]["prompt"]]),
            json!([pending.id, fixture["outgoing"]["prompt"]]),
        ]
    );
    session.stopping = true;
    let stopping = chat_view(&session, &agent, &policy, true);
    assert!(DocksInput::of(&stopping).approvals.is_empty());
}
