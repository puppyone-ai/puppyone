use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn secrets_are_redacted_in_text_and_keys() {
    assert_eq!(
        redact_secret_text("key sk-abcdefghijklmnop and Bearer abcdefghijklmnopq"),
        "key [redacted] and Bearer [redacted]"
    );
    assert_eq!(
        redact_secret_text("api_key = hunter2, ok"),
        "api_key = [redacted], ok"
    );
    assert_eq!(
        redact_secret_text("OPENAI_API_KEY=abc def"),
        "OPENAI_API_KEY=[redacted] def"
    );
    assert_eq!(
        redact_secrets(
            &json!({"Api-Key": "x", "nested": {"text": "ghp_abcdefghijklmnopqrstuvwxyz"}, "__proto__": 1})
        ),
        json!({"Api-Key": "[redacted]", "nested": {"text": "[redacted]"}})
    );
}

#[test]
fn renderer_values_are_bounded() {
    let long = "x".repeat(10);
    assert_eq!(
        bound_renderer_value_with(&json!({"a": long}), 4),
        json!({"a": "xxxx\n… output truncated"})
    );
}

// `tests/unit/agent/events/electron.agent-events.test.mjs`.

#[test]
fn validates_a_versioned_normalized_event_and_rejects_unknown_vocabulary() {
    let input = |event_type: &str| EnvelopeInput {
        sequence: 1,
        session_id: "session-1".into(),
        runtime_id: "fake-runtime".into(),
        event_type: event_type.into(),
        ..Default::default()
    };
    let event = create_agent_event_envelope(EnvelopeInput {
        payload: json!({"delta": "hello"}),
        ..input("assistant.delta")
    })
    .unwrap();
    assert!(is_agent_event_envelope(&event));
    let message = create_agent_event_envelope(input("codex/raw/event"))
        .unwrap_err()
        .0;
    assert!(
        message.contains("Invalid normalized AgentEvent"),
        "{message}"
    );
    assert!(
        create_agent_event_envelope(EnvelopeInput {
            provider_session_id: Some("x".repeat(513)),
            ..input("assistant.delta")
        })
        .unwrap_err()
        .0
        .contains("Invalid normalized")
    );
}

#[test]
fn bounds_hostile_object_shapes_before_renderer_delivery() {
    let payload: Value = serde_json::from_str(
            r#"{"__proto__":{"polluted":true},"constructor":{"prototype":{"polluted":true}},"label":"ok","unknown":"drop"}"#,
        )
        .unwrap();
    let event = create_agent_event_envelope(EnvelopeInput {
        sequence: 1,
        session_id: "session-1".into(),
        runtime_id: "fake-runtime".into(),
        event_type: "tool.completed".into(),
        payload,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(event["payload"], json!({"label": "ok"}));
}

#[test]
fn applies_one_aggregate_text_and_node_budget_across_nested_renderer_payloads() {
    // Owned Rust strings need no 1.3 GiB allocation to exceed the same aggregate budget.
    let chunk = "x".repeat(1024);
    let payload: Value = Value::Object(
        (0..200)
            .map(|index| {
                (
                    format!("branch-{index}"),
                    Value::Array(vec![Value::from(chunk.as_str()); 200]),
                )
            })
            .collect(),
    );
    let serialized = serde_json::to_string(&bound_renderer_value(&payload)).unwrap();
    assert!(serialized.len() < limits::MAX_TOTAL_TEXT as usize + 40_000);
    assert!(serialized.contains("truncated"));
}

#[test]
fn redacts_common_credential_shapes_recursively_before_renderer_delivery() {
    let redacted = redact_secrets(&json!({
        "authorization": "Bearer abcdefghijklmnopqrstuvwxyz",
        "nested": {"apiKey": "sk-abcdefghijklmnopqrstuvwxyz"},
        "message": "refresh_token=secret-value",
    }));
    let text = redacted.to_string();
    assert!(!text.contains("abcdefghijklmnopqrstuvwxyz") && !text.contains("secret-value"));
    assert_eq!(
        redact_secret_text("Bearer abcdefghijklmnopqrstuvwxyz"),
        "Bearer [redacted]"
    );
}

#[test]
fn preserves_token_usage_metrics_while_redacting_common_environment_secrets() {
    let usage = json!({"inputTokens": 1200, "cachedInputTokens": 400, "outputTokens": 88, "totalTokens": 1288});
    let redacted =
        redact_secrets(&json!({"tokenUsage": usage, "accessToken": "secret-access-token"}));
    assert_eq!(redacted["tokenUsage"], usage);
    assert_eq!(redacted["accessToken"], "[redacted]");
    assert_eq!(
        redact_secret_text("AWS_SECRET_ACCESS_KEY=very-secret-value"),
        "AWS_SECRET_ACCESS_KEY=[redacted]"
    );
    assert_eq!(
        redact_secret_text("CLIENT_SECRET=very-secret-value"),
        "CLIENT_SECRET=[redacted]"
    );
}

#[test]
fn envelopes_bound_assistant_text_and_strip_native_fields() {
    let event = create_agent_event_envelope(EnvelopeInput {
        sequence: 1,
        session_id: "s".into(),
        runtime_id: "codex".into(),
        event_type: "assistant.delta".into(),
        payload: json!({"delta": "token sk-abcdefghijklmnop", "private": true}),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(event["payload"], json!({"delta": "token [redacted]"}));
    assert_eq!(event["provider"], "codex");
    assert!(event["turnId"].is_null());
    assert!(
        create_agent_event_envelope(EnvelopeInput {
            sequence: 0,
            session_id: "s".into(),
            runtime_id: "codex".into(),
            event_type: "assistant.delta".into(),
            ..Default::default()
        })
        .is_err()
    );
}
