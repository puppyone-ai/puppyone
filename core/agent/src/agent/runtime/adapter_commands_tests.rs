//! Golden shapes: every typed adapter command serializes to exactly the JSON
//! the engine sent before the commands were typed, and reads back.
use super::*;
use core::prelude::v1::test;
use serde_json::{Value, json};

fn round_trip<T>(typed: &T, golden: Value)
where
    T: AdapterCommand + PartialEq + std::fmt::Debug,
{
    assert_eq!(typed.to_value(), golden);
    assert_eq!(&T::from_value(&golden).unwrap(), typed);
}

#[test]
fn session_selection_keeps_model_and_drops_absent_effort_and_mode() {
    round_trip(
        &SessionSelection { model: Some("gpt-5.4".into()), effort: Some("high".into()), mode: None },
        json!({"model": "gpt-5.4", "effort": "high"}),
    );
    round_trip(
        &SessionSelection { model: None, effort: None, mode: Some("plan".into()) },
        json!({"model": null, "mode": "plan"}),
    );
}

#[test]
fn session_resume_is_the_thread_and_the_selection() {
    round_trip(
        &SessionResume {
            thread_id: Some("thread-1".into()),
            selection: SessionSelection { model: Some("m".into()), effort: None, mode: None },
        },
        json!({"threadId": "thread-1", "model": "m"}),
    );
}

#[test]
fn turn_start_carries_prompt_selection_and_every_reference_list() {
    let reference = json!({"kind": "staged-attachment", "token": "t1"});
    let entry = json!({"kind": "workspace-entry", "path": "a.md"});
    round_trip(
        &TurnStart {
            prompt: "hello".into(),
            client_user_message_id: Some("user-1".into()),
            model: Some("m".into()),
            effort: None,
            mode: Some("default".into()),
            references: vec![reference.clone(), entry.clone()],
            attachments: vec![reference.clone()],
            context_references: vec![entry.clone()],
        },
        json!({
            "prompt": "hello", "clientUserMessageId": "user-1", "model": "m", "mode": "default",
            "references": [reference, entry], "attachments": [reference], "contextReferences": [entry],
        }),
    );
}

#[test]
fn a_turn_without_a_user_message_id_lets_the_runtime_mint_one() {
    round_trip(
        &TurnStart { prompt: "p".into(), ..Default::default() },
        json!({"prompt": "p", "model": null, "mode": null, "references": [], "attachments": [], "contextReferences": []}),
    );
}

#[test]
fn turn_started_reads_the_turn_id() {
    assert_eq!(
        TurnStarted::from_value(&json!({"turnId": "turn-9", "extra": 1})).unwrap(),
        TurnStarted { turn_id: "turn-9".into(), client_user_message_id: None }
    );
    assert_eq!(TurnStarted::from_value(&json!({})).unwrap(), TurnStarted::default());
    round_trip(
        &TurnStarted { turn_id: "t".into(), client_user_message_id: Some("m".into()) },
        json!({"turnId": "t", "clientUserMessageId": "m"}),
    );
    assert_eq!(TurnStarted { turn_id: "t".into(), client_user_message_id: None }.to_value(), json!({"turnId": "t"}));
}

#[test]
fn steer_interrupt_and_resolutions_keep_their_shapes() {
    round_trip(
        &TurnSteer { turn_id: "t".into(), message: "shorter".into(), references: vec![] },
        json!({"turnId": "t", "message": "shorter", "references": []}),
    );
    round_trip(&TurnInterrupt { turn_id: "t".into() }, json!({"turnId": "t"}));
    round_trip(
        &ApprovalResolution {
            request_id: "r".into(),
            decision: "accept".into(),
            thread_id: Some("thread".into()),
            turn_id: "t".into(),
        },
        json!({"requestId": "r", "decision": "accept", "threadId": "thread", "turnId": "t"}),
    );
    round_trip(
        &ApprovalResolution { request_id: "r".into(), decision: "decline".into(), thread_id: None, turn_id: "t".into() },
        json!({"requestId": "r", "decision": "decline", "threadId": null, "turnId": "t"}),
    );
    round_trip(
        &QuestionResolution {
            request_id: "r".into(),
            answers: vec![vec!["Yes".into()]],
            rejected: false,
            turn_id: "t".into(),
        },
        json!({"requestId": "r", "answers": [["Yes"]], "rejected": false, "turnId": "t"}),
    );
}
