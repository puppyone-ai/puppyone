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
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/puppyone_agent/wire.rs"]
mod unit_tests;
