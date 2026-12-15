use super::super::codex_events::{
    normalize_codex_notification_typed, read_codex_user_message_text, summarize_file_changes,
};
use super::super::codex_history_projection::normalize_historical_thread_typed;
use crate::agent::contract::dto::EventPayload;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn decodes_user_message_content_from_both_plain_strings_and_block_arrays() {
    let string_item = json!({
        "id": "u-1",
        "type": "userMessage",
        "content": "Plain string prompt"
    });
    assert_eq!(
        read_codex_user_message_text(Some(&string_item)),
        "Plain string prompt"
    );

    let blocks_item = json!({
        "id": "u-2",
        "type": "userMessage",
        "content": [
            { "type": "text", "text": "Line 1" },
            { "type": "image", "url": "data:image/png;base64,abc" },
            { "type": "input_text", "text": "Line 2" }
        ]
    });
    assert_eq!(
        read_codex_user_message_text(Some(&blocks_item)),
        "Line 1\nLine 2"
    );
}

#[test]
fn decodes_file_change_kind_from_string_or_tagged_object() {
    let changes = summarize_file_changes(Some(&json!([
        { "path": "src/a.rs", "kind": "create", "diff": "+a" },
        { "path": "src/b.rs", "kind": { "type": "delete" }, "diff": "-b" },
        { "path": "src/c.rs", "kind": {}, "diff": "~c" }
    ])));
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0]["kind"], "create");
    assert_eq!(changes[1]["kind"], "delete");
    assert_eq!(changes[2]["kind"], "update");
}

#[test]
fn normalizes_codex_notifications_and_history_into_typed_adapter_events() {
    let started = normalize_codex_notification_typed(&json!({
        "method": "thread/started",
        "params": {
            "thread": {
                "id": "thread-typed-1",
                "name": "Typed Codex",
                "createdAt": 1_788_000_000,
                "updatedAt": 1_788_000_010
            }
        }
    }));
    assert_eq!(started.len(), 1);
    assert_eq!(
        started[0].provider_session_id.as_deref(),
        Some("thread-typed-1")
    );
    assert!(matches!(
        &started[0].payload,
        EventPayload::SessionStarted(p) if p.title.as_deref() == Some("Typed Codex")
    ));

    let delta = normalize_codex_notification_typed(&json!({
        "method": "item/agentMessage/delta",
        "params": {
            "threadId": "thread-typed-1",
            "turnId": "turn-1",
            "itemId": "msg-1",
            "delta": "Hello typed Codex"
        }
    }));
    assert_eq!(delta.len(), 1);
    assert!(matches!(
        &delta[0].payload,
        EventPayload::AssistantDelta(p) if p.delta == "Hello typed Codex"
    ));

    let history = normalize_historical_thread_typed(&json!({
        "id": "thread-typed-1",
        "turns": [{
            "id": "turn-1",
            "status": "completed",
            "items": [
                { "id": "u-1", "type": "userMessage", "content": "Explain wire typing" },
                { "id": "a-1", "type": "agentMessage", "text": "It decodes JSON once at the edge." }
            ]
        }]
    }));
    assert!(matches!(
        history.first().map(|e| &e.payload),
        Some(EventPayload::TurnStarted(p)) if p.prompt == "Explain wire typing" && p.restored
    ));
    assert!(history.iter().any(|e| matches!(
        &e.payload,
        EventPayload::AssistantCompleted(p) if p.text == "It decodes JSON once at the edge."
    )));
    assert!(matches!(
        history.last().map(|e| &e.payload),
        Some(EventPayload::TurnCompleted(p)) if p.restored
    ));
}
