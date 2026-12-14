//! Typed wire decoders for Pi RPC session events, history messages, tool
//! results, and usage payloads.
//!
//! Shared by both the external `pi` runtime and PuppyOne's built-in
//! `puppyone-agent` runtime (which executes over `puppyone-pi-rpc-v1`).
use crate::text;
use serde::Deserialize;
use serde_json::Value;

const MAX_PI_TEXT: usize = 32 * 1024;

/// Polymorphic Pi message `content`: either a plain string or an array of
/// structured content blocks (`text`, `thinking`, `toolCall`).
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum PiMessageContent {
    Text(String),
    Blocks(Vec<PiContentBlock>),
}

/// One structured block inside a Pi assistant/user/tool-result `content` array.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PiContentBlock {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: Option<Value>,
    pub id: Option<String>,
    pub name: Option<Value>,
    pub arguments: Option<Value>,
}

fn bound_value_text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(|raw| text::head16(raw, MAX_PI_TEXT).to_string())
        .unwrap_or_default()
}

impl PiMessageContent {
    /// Extract bounded plain text across either string or block-array shapes.
    pub fn extract_text(&self) -> String {
        match self {
            Self::Text(raw) => text::head16(raw, MAX_PI_TEXT).to_string(),
            Self::Blocks(blocks) => blocks
                .iter()
                .filter(|block| block.kind.as_deref() == Some("text"))
                .map(|block| bound_value_text(block.text.as_ref()))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

/// Typed Pi `assistantMessageEvent` inside a `message_update` frame.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PiAssistantMessageEvent {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(rename = "contentIndex")]
    pub content_index: Option<Value>,
    pub delta: Option<String>,
}

impl PiAssistantMessageEvent {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// Typed Pi message (`user`, `assistant`, or `toolResult`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PiMessage {
    pub role: Option<String>,
    pub content: Option<PiMessageContent>,
    pub usage: Option<Value>,
    #[serde(rename = "stopReason")]
    pub stop_reason: Option<Value>,
    #[serde(rename = "errorMessage")]
    pub error_message: Option<Value>,
    #[serde(rename = "toolCallId")]
    pub tool_call_id: Option<String>,
    #[serde(rename = "toolName")]
    pub tool_name: Option<Value>,
    #[serde(rename = "isError")]
    pub is_error: Option<Value>,
}

impl PiMessage {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    pub fn text(&self) -> String {
        self.content
            .as_ref()
            .map(PiMessageContent::extract_text)
            .unwrap_or_default()
    }
}

/// Structured `details` on a Pi `edit` tool result carrying a native diff/patch.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PiToolResultDetails {
    pub patch: Option<String>,
    pub diff: Option<String>,
}

impl PiToolResultDetails {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// Polymorphic Pi tool result (`partialResult`, `result`, or `toolResult` message).
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum PiToolResultWire {
    Text(String),
    Structured {
        content: Option<Vec<PiContentBlock>>,
        details: Option<PiToolResultDetails>,
    },
}

impl PiToolResultWire {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    /// Raw (unredacted) output text from either plain string or `content` blocks.
    pub fn raw_text(&self) -> String {
        match self {
            Self::Text(raw) => raw.clone(),
            Self::Structured { content, .. } => content
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|part| part.kind.as_deref() == Some("text"))
                .map(|part| bound_value_text(part.text.as_ref()))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    pub fn details(&self) -> Option<&PiToolResultDetails> {
        match self {
            Self::Structured { details, .. } => details.as_ref(),
            Self::Text(_) => None,
        }
    }
}

/// Typed Pi `usage` object.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PiUsageWire {
    pub input: Option<Value>,
    pub output: Option<Value>,
    #[serde(rename = "cacheRead")]
    pub cache_read: Option<Value>,
    #[serde(rename = "cacheWrite")]
    pub cache_write: Option<Value>,
    #[serde(rename = "totalTokens")]
    pub total_tokens: Option<Value>,
    pub cost: Option<Value>,
}

impl PiUsageWire {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

#[cfg(test)]
mod unit_tests {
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
}
