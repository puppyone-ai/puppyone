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
            computer: None,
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

/// What an adapter answers reads back exactly: the typed result serializes
/// to the JSON the adapter built, runtime-specific keys included.
fn reads_back<T>(golden: Value) -> T
where
    T: AdapterCommand + std::fmt::Debug,
{
    let typed = T::from_value(&golden).unwrap();
    assert_eq!(typed.to_value(), golden);
    typed
}

#[test]
fn an_inspection_reads_back_exactly_with_its_runtime_specific_keys() {
    let inspection: AdapterInspection = reads_back(json!({
        "runtime": {"id": "example-runtime", "displayName": "Example"},
        "readiness": {"status": "ready", "code": "READY"},
        "account": {"status": "authenticated", "label": "me@example.com"},
        "providers": [{"id": "openai", "name": "OpenAI"}],
        "models": [{"id": "gpt-5.4", "model": "gpt-5.4", "displayName": "GPT-5.4"}],
        "modes": [{"id": "plan", "name": "Plan"}],
        "commands": [{"name": "compact"}],
        "capabilities": {"steerTurn": true},
        "warnings": ["Using a cached model list."],
        "sessionHistory": {"source": "native"},
    }));
    assert_eq!(inspection.models.as_deref().map(<[Value]>::len), Some(1));
    assert_eq!(inspection.warnings.as_deref(), Some(&["Using a cached model list.".to_string()][..]));
    assert_eq!(inspection.account.as_ref().unwrap()["status"], "authenticated");
    assert_eq!(inspection.other["sessionHistory"], json!({"source": "native"}));
}

#[test]
fn an_inspection_keeps_a_null_account_readiness_and_runtime() {
    let inspection: AdapterInspection = reads_back(json!({
        "runtime": null, "readiness": null, "account": null, "capabilities": null,
    }));
    assert_eq!(inspection.account, Some(Value::Null));
    assert_eq!(AdapterInspection::from_value(&json!({})).unwrap().account, None);
}

/// The contract reads a missing list and a `null` one alike
/// (`assert_agent_inspection`, `normalize_inspection`): a `null` list
/// reads as absent.
#[test]
fn an_inspection_reads_a_null_list_as_absent() {
    let inspection = AdapterInspection::from_value(&json!({"models": null, "warnings": null})).unwrap();
    assert_eq!(inspection.models, None);
    assert_eq!(inspection.to_value(), json!({}));
    assert!(AdapterInspection::from_value(&json!(["not", "a", "record"])).is_err());
}

#[test]
fn a_provider_session_reads_its_native_identity_and_selection() {
    let record: ProviderSessionRecord = reads_back(json!({
        "providerSessionId": "thread-1",
        "title": "Fix the build",
        "model": "gpt-5.4",
        "effort": "high",
        "mode": "default",
        "createdAt": "2026-12-10T01:00:00.000Z",
        "updatedAt": "2026-12-10T01:01:00.000Z",
        "modelBindingRevision": "mc_1:rev",
        "sourceScopeId": "local:abc",
    }));
    assert_eq!(record.provider_session_id.as_deref(), Some("thread-1"));
    assert_eq!(record.model_binding_revision.as_deref(), Some("mc_1:rev"));
    assert_eq!(record.other["sourceScopeId"], "local:abc");
    let unnamed = ProviderSessionRecord::from_value(&json!({"providerSessionId": null})).unwrap();
    assert_eq!(unnamed.provider_session_id, None);
    assert_eq!(unnamed.to_value(), json!({}));
    // A runtime's raw value the engine never read (a unix time, a number
    // for an id) is still not an error: it reads as absent, as before.
    let raw = ProviderSessionRecord::from_value(&json!({
        "providerSessionId": 42,
        "createdAt": 1_788_000_000,
        "title": "Kept",
    }))
    .unwrap();
    assert_eq!(raw.provider_session_id, None);
    assert_eq!(raw.created_at, None);
    assert_eq!(raw.title.as_deref(), Some("Kept"));
    assert_eq!(ProviderSessionRecord::from_value(&Value::Null).unwrap(), ProviderSessionRecord::default());
}
