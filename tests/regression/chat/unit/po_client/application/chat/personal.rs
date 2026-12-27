use super::*;
use serde_json::{Value, json};

fn plan(intent: Value) -> Result<Value, &'static str> {
    let action = serde_json::from_value::<PersonalAction>(intent).map_err(|_| "invalid_intent")?;
    Ok(serde_json::to_value(action.prepare()?).unwrap())
}

#[test]
fn saved_turn_binds_its_own_workspace_without_retargeting() {
    let turn =
        json!({"sessionId": "s", "requestId": "k", "parts":[{"type":"text","text":"hello"}]});
    let planned = plan(json!({"kind":"submit","turn":turn})).unwrap();
    assert_eq!(planned["workspace"], "s");
    assert_eq!(planned["request"]["op"], "submit");
    assert_eq!(planned["request"]["turn"], turn);
    assert!(plan(json!({"kind":"submit","turn":turn,"session":"other"})).is_err());
    assert!(plan(json!({"kind":"submit","turn":{"parts":[]}})).is_err());
    assert!(
        SessionRequest::agent(
            Agent::GetRuns {
                session_id: "s".into()
            },
            Some("x".into())
        )
        .is_err()
    );
}

#[test]
fn personal_files_use_folder_relative_names_and_cannot_inject_another_operation() {
    assert_eq!(
        plan(json!({"kind":"listFiles","path":""})).unwrap(),
        json!({"channel":"files","request":{"action":"list","path":""}})
    );
    for bad in [
        "",
        "/etc",
        "..",
        ".git/config",
        "dir/../secret",
        "dir\\name",
    ] {
        assert!(plan(json!({"kind":"readFile","path":bad})).is_err());
    }
    assert!(plan(json!({"kind":"readFile","path":"a","action":"delete"})).is_err());
    assert!(plan(json!({"kind":"localDirectory"})).is_err());
}

#[test]
fn run_controls_and_events_have_explicit_session_ownership() {
    let stop = plan(json!({"kind":"stop","run":"r","session":"s"})).unwrap();
    assert_eq!(
        stop,
        json!({"channel":"agent","workspace":"s","request":{
            "op":"control","run_id":"r","action":{"action":"stop"}
        }})
    );
    let receipt = plan(json!({"kind":"receipt","request":"k"})).unwrap();
    assert!(receipt.get("workspace").is_none());
    assert_eq!(receipt["request"]["op"], "receipt");
    assert!(plan(json!({"kind":"watch","run":"r","after":0})).is_err());
    assert!(plan(json!({"kind":"decide","run":"r","session":"s","allow":true})).is_err());
}
