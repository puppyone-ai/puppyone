use super::super::puppyone_agent_adapter::without_unverified_cost_typed;
use super::*;
use crate::agent::contract::dto::{EventPayload, NormalizedAdapterEvent};
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn decodes_openai_sse_chunks_including_string_and_array_content_tool_calls_and_errors() {
    let plain = ChatCompletionChunk::from_sse_json(
            r#"{"choices":[{"delta":{"content":"Hel","reasoning_content":"think","tool_calls":[{"index":0,"id":"call-1","function":{"name":"read","arguments":"{}"}}]}}],"usage":{"prompt_tokens":12,"completion_tokens":4}}"#,
        )
        .unwrap();
    let delta = plain.first_delta().unwrap();
    assert_eq!(delta.content.as_ref().unwrap().text_segments(), ["Hel"]);
    assert_eq!(delta.reasoning_text(), Some("think"));
    assert_eq!(delta.tool_calls.as_ref().unwrap()[0].index, Some(0));
    assert!(plain.usage.is_some());

    let array_content = ChatCompletionChunk::from_sse_json(
            r#"{"choices":[{"delta":{"content":[{"type":"text","text":"Part A"},{"type":"text","text":"Part B"}]}}]}"#,
        )
        .unwrap();
    assert_eq!(
        array_content
            .first_delta()
            .unwrap()
            .content
            .as_ref()
            .unwrap()
            .text_segments(),
        ["Part A", "Part B"]
    );

    let err_obj = ChatCompletionChunk::from_sse_json(
        r#"{"error":{"code":"ai_rate_limited","message":"slow down"}}"#,
    )
    .unwrap();
    assert_eq!(
        err_obj.error.as_ref().and_then(StreamErrorPayload::code),
        Some("ai_rate_limited")
    );
    assert_eq!(
        err_obj.error.as_ref().and_then(StreamErrorPayload::message),
        Some("slow down")
    );

    let err_str = ChatCompletionChunk::from_sse_json(r#"{"error":"upstream failed"}"#).unwrap();
    assert_eq!(
        err_str.error.as_ref().and_then(StreamErrorPayload::message),
        Some("upstream failed")
    );
}

#[test]
fn strips_unverified_cost_on_typed_usage_adapter_events() {
    let usage = NormalizedAdapterEvent::from_value(&json!({
        "type": "usage.updated",
        "providerSessionId": "built-in-1",
        "turnId": "turn-1",
        "itemId": null,
        "payload": {
            "inputTokens": 100,
            "outputTokens": 50,
            "cost": { "amount": 0, "currency": "USD" }
        }
    }))
    .unwrap();
    let cleaned = without_unverified_cost_typed(usage);
    assert!(matches!(
        &cleaned.payload,
        EventPayload::UsageUpdated(metrics) if metrics.cost.is_none()
    ));
}
