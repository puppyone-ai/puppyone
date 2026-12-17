use super::super::pi_event_normalizer::{
    PiEventState, normalize_pi_history_typed, normalize_pi_rpc_event_typed,
};
use super::*;
use crate::agent::contract::dto::EventPayload;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn decodes_pi_message_content_and_tool_results_across_string_and_block_shapes() {
    let string_msg = PiMessage::from_value(&json!({
        "role": "user",
        "content": "Plain user text"
    }))
    .unwrap();
    assert_eq!(string_msg.text(), "Plain user text");

    let block_msg = PiMessage::from_value(&json!({
        "role": "user",
        "content": [
            { "type": "text", "text": "Part 1" },
            { "type": "image", "data": "abc" },
            { "type": "text", "text": "Part 2" }
        ]
    }))
    .unwrap();
    assert_eq!(block_msg.text(), "Part 1\nPart 2");

    let plain_result = PiToolResultWire::from_value(&json!("raw stdout")).unwrap();
    assert_eq!(plain_result.raw_text(), "raw stdout");
    assert!(plain_result.details().is_none());

    let structured = PiToolResultWire::from_value(&json!({
        "content": [{ "type": "text", "text": "edited" }],
        "details": { "patch": "@@ -1 +1 @@\n-old\n+new" }
    }))
    .unwrap();
    assert_eq!(structured.raw_text(), "edited");
    assert_eq!(
        structured.details().and_then(|d| d.patch.as_deref()),
        Some("@@ -1 +1 @@\n-old\n+new")
    );
}

#[test]
fn normalizes_pi_rpc_stream_and_history_into_typed_adapter_events() {
    let mut state = PiEventState::new(Some("turn-pi-1"), Some("pi-sess-1"), "pi", "Pi");
    let delta = normalize_pi_rpc_event_typed(
        &json!({
            "type": "message_update",
            "assistantMessageEvent": {
                "type": "text_delta",
                "contentIndex": 0,
                "delta": "Hello Pi"
            }
        }),
        &mut state,
    );
    assert_eq!(delta.len(), 1);
    assert!(matches!(
        &delta[0].payload,
        EventPayload::AssistantDelta(p) if p.delta == "Hello Pi"
    ));

    let end = normalize_pi_rpc_event_typed(
        &json!({
            "type": "message_end",
            "message": {
                "role": "assistant",
                "content": [{ "type": "text", "text": "Hello Pi!" }],
                "usage": { "input": 10, "output": 5, "totalTokens": 15 }
            }
        }),
        &mut state,
    );
    assert!(end.iter().any(|e| matches!(
        &e.payload,
        EventPayload::AssistantCompleted(p) if p.text == "Hello Pi!"
    )));
    assert!(end.iter().any(|e| matches!(
        &e.payload,
        EventPayload::UsageUpdated(p)
            if p.total_tokens.as_ref().and_then(Value::as_f64) == Some(15.0)
    )));

    let history = normalize_pi_history_typed(
        &[
            json!({ "role": "user", "content": "Check status" }),
            json!({
                "role": "assistant",
                "content": [{ "type": "text", "text": "All good" }]
            }),
        ],
        Some("pi-sess-1"),
        Some("pi"),
        Some("Pi"),
    );
    assert!(matches!(
        history.first().map(|e| &e.payload),
        Some(EventPayload::TurnStarted(p)) if p.prompt == "Check status" && p.restored
    ));
    assert!(history.iter().any(|e| matches!(
        &e.payload,
        EventPayload::AssistantCompleted(p) if p.text == "All good" && p.restored
    )));
}
