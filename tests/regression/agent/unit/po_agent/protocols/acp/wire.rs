use super::super::acp_event_normalizer::{AcpEventNormalizer, normalize_acp_prompt_usage};
use super::super::acp_history_replay::AcpHistoryReplay;
use super::*;
use crate::agent::contract::dto::EventPayload;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn decodes_acp_content_blocks_plain_strings_and_diff_old_text_null_distinction() {
    let block = AcpContentWire::from_value(&json!({ "type": "text", "text": "hello" })).unwrap();
    assert_eq!(block.render_text(None, true), "hello");

    let plain = AcpContentWire::from_value(&json!("plain chunk")).unwrap();
    assert_eq!(plain.render_text(None, true), "plain chunk");

    let resource = AcpContentWire::from_value(&json!({
        "type": "resource",
        "resource": { "text": "file body" }
    }))
    .unwrap();
    assert_eq!(resource.render_text(None, false), "file body");

    let created = AcpToolContentPart::from_value(&json!({
        "type": "diff",
        "path": "src/new.rs",
        "oldText": null,
        "newText": "fn main() {}"
    }))
    .unwrap();
    assert_eq!(created.old_text, Some(Value::Null));

    let omitted = AcpToolContentPart::from_value(&json!({
        "type": "diff",
        "path": "src/existing.rs",
        "newText": "fn main() {}"
    }))
    .unwrap();
    assert_eq!(omitted.old_text, None);
}

#[test]
fn normalizes_acp_stream_and_history_replay_into_typed_adapter_events() {
    let mut normalizer = AcpEventNormalizer::new(Some("turn-acp-1"));
    let chunk_events = normalizer.normalize_typed(&json!({
        "sessionId": "acp-sess-1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "messageId": "msg-1",
            "content": { "type": "text", "text": "Working on it." }
        }
    }));
    assert_eq!(chunk_events.len(), 1);
    assert!(matches!(
        &chunk_events[0].payload,
        EventPayload::AssistantDelta(p) if p.delta == "Working on it."
    ));

    let completed = normalizer.complete_assistant_typed(Some("acp-sess-1"));
    assert_eq!(completed.len(), 1);
    assert!(matches!(
        &completed[0].payload,
        EventPayload::AssistantCompleted(p) if p.text == "Working on it."
    ));

    let usage = normalize_acp_prompt_usage(Some(&json!({
        "inputTokens": 120,
        "outputTokens": 45,
        "totalTokens": 165
    })))
    .unwrap();
    assert_eq!(usage["inputTokens"], 120);
    assert_eq!(usage["outputTokens"], 45);
    assert_eq!(usage["totalTokens"], 165);

    let mut replay = AcpHistoryReplay::new();
    replay.accept(&json!({
        "sessionId": "acp-sess-1",
        "update": {
            "sessionUpdate": "user_message_chunk",
            "messageId": "user-1",
            "content": "Replay plain prompt"
        }
    }));
    replay.accept(&json!({
        "sessionId": "acp-sess-1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "messageId": "asst-1",
            "content": { "type": "text", "text": "Replay answer" }
        }
    }));
    let replayed = replay.events_typed(Some("acp-sess-1"));
    assert!(matches!(
        replayed.first().map(|e| &e.payload),
        Some(EventPayload::TurnStarted(p)) if p.prompt == "Replay plain prompt" && p.restored
    ));
    assert!(replayed.iter().any(|e| matches!(
        &e.payload,
        EventPayload::AssistantCompleted(p) if p.text == "Replay answer"
    )));
}
