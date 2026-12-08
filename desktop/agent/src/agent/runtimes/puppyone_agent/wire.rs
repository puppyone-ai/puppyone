//! Typed wire decoders for PuppyOne Built-in Agent's OpenAI-compatible
//! Chat Completions SSE stream chunks and stream error frames.
//!
//! Built-in Agent session events and history flow through `protocols::pi_rpc::wire`;
//! this module types the remaining raw wire boundary between model endpoints
//! (user BYOK and PuppyOne compute) and `model_client::Parser`.
use serde::Deserialize;
use serde_json::Value;

/// One decoded `data: {...}` SSE frame from an OpenAI-compatible Chat
/// Completions stream.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatCompletionChunk {
    pub error: Option<StreamErrorPayload>,
    pub usage: Option<Value>,
    #[serde(default)]
    pub choices: Vec<ChatChoiceChunk>,
}

impl ChatCompletionChunk {
    pub fn from_sse_json(data: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(data)
    }

    pub fn first_delta(&self) -> Option<&ChatDelta> {
        self.choices
            .first()
            .and_then(|choice| choice.delta.as_ref())
    }
}

/// Polymorphic SSE `{"error": ...}` payload: a plain string, a structured
/// `{ code, message }` error object, or another JSON value.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum StreamErrorPayload {
    Message(String),
    Object {
        code: Option<String>,
        message: Option<String>,
    },
    Other(Value),
}

impl StreamErrorPayload {
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Object { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Message(msg) => Some(msg.as_str()),
            Self::Object { message, .. } => message.as_deref(),
            Self::Other(_) => None,
        }
    }
}

/// One element of `choices[]` in a streaming Chat Completions chunk.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatChoiceChunk {
    pub delta: Option<ChatDelta>,
}

/// Polymorphic `delta.content`: standard OpenAI plain string or structured
/// text-part array emitted by some OpenAI-compatible relays.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ChatDeltaContent {
    Text(String),
    Parts(Vec<ChatDeltaContentPart>),
}

/// One structured part inside `delta.content` when emitted as an array.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatDeltaContentPart {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: Option<String>,
}

impl ChatDeltaContent {
    /// Collect text delta segments without dropping array-encoded text chunks.
    pub fn text_segments(&self) -> Vec<&str> {
        match self {
            Self::Text(raw) => vec![raw.as_str()],
            Self::Parts(parts) => parts
                .iter()
                .filter(|part| part.kind.as_deref().is_none_or(|k| k == "text"))
                .filter_map(|part| part.text.as_deref())
                .collect(),
        }
    }
}

/// One streamed `delta` inside `choices[0].delta`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatDelta {
    pub content: Option<ChatDeltaContent>,
    pub reasoning_content: Option<String>,
    pub reasoning: Option<String>,
    pub reasoning_details: Option<Vec<Value>>,
    pub tool_calls: Option<Vec<ChatToolCallDelta>>,
}

impl ChatDelta {
    /// First non-empty plain reasoning delta (`reasoning_content` takes precedence over `reasoning`).
    pub fn reasoning_text(&self) -> Option<&str> {
        self.reasoning_content
            .as_deref()
            .or(self.reasoning.as_deref())
            .filter(|t| !t.is_empty())
    }
}

/// One streamed entry in `choices[0].delta.tool_calls[]`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatToolCallDelta {
    pub index: Option<u64>,
    pub id: Option<String>,
    pub function: Option<ChatFunctionDelta>,
}

/// Function fragment inside a streamed tool call delta.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChatFunctionDelta {
    pub name: Option<String>,
    pub arguments: Option<String>,
}

#[cfg(test)]
mod unit_tests {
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
}
