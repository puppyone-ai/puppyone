//! Typed wire decoders for Codex app-server JSON-RPC notifications and
//! historical thread snapshots.
//!
//! Decoding Codex wire envelopes through typed serde models prevents silent
//! shape mismatches (such as `userMessage.content` arriving as a plain string
//! vs. structured content blocks, or `fileChange.changes[].kind` arriving as a
//! string vs. a `{ "type": ... }` tagged object).
use crate::agent::contract::js;
use crate::text;
use serde::Deserialize;
use serde_json::Value;

const MAX_CODEX_USER_TEXT: usize = 128 * 1024;

/// Outer Codex JSON-RPC notification frame (`{ method, params }`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexNotification {
    pub method: Option<String>,
    pub params: Option<Value>,
}

impl CodexNotification {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// Polymorphic `userMessage.content` wire shape: either a plain string or an
/// array of structured content blocks.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum CodexUserContent {
    Text(String),
    Blocks(Vec<CodexUserContentBlock>),
}

/// One block inside `userMessage.content`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexUserContentBlock {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: Option<String>,
}

impl CodexUserContent {
    /// Extract bounded user-authored text from either wire shape.
    pub fn extract_text(&self) -> String {
        let joined = match self {
            Self::Text(raw) => raw.clone(),
            Self::Blocks(blocks) => blocks
                .iter()
                .filter(|block| matches!(block.kind.as_deref(), Some("text" | "input_text")))
                .filter_map(|block| block.text.as_deref())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        text::head16(&joined, MAX_CODEX_USER_TEXT).to_string()
    }
}

/// Typed `userMessage` item fields needed for prompt extraction and identity.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexUserMessageItem {
    pub id: Option<Value>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Value>,
    pub content: Option<CodexUserContent>,
}

impl CodexUserMessageItem {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    pub fn text(&self) -> String {
        self.content
            .as_ref()
            .map(CodexUserContent::extract_text)
            .unwrap_or_default()
    }
}

/// Polymorphic `fileChange.changes[].kind`: either a plain string (`"update"`)
/// or an object carrying `{ "type": "create" }`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum CodexFileChangeKind {
    Name(String),
    Tagged {
        #[serde(rename = "type")]
        kind: Option<Value>,
    },
    Other(Value),
}

impl CodexFileChangeKind {
    pub fn into_value(self) -> Value {
        match self {
            Self::Name(name) => Value::from(name),
            Self::Tagged { kind } => kind
                .filter(js::truthy)
                .unwrap_or_else(|| Value::from("update")),
            Self::Other(_) => Value::from("update"),
        }
    }
}

/// One raw file-change entry in a Codex `fileChange` item or patch notification.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexFileChange {
    pub path: Option<Value>,
    pub kind: Option<CodexFileChangeKind>,
    pub diff: Option<Value>,
}

impl CodexFileChange {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    pub fn kind_value(self) -> (Option<Value>, Value, Option<Value>) {
        let kind = self
            .kind
            .map(CodexFileChangeKind::into_value)
            .unwrap_or_else(|| Value::from("update"));
        (self.path, kind, self.diff)
    }
}

/// One raw step inside a Codex `turn/plan/updated` notification.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexPlanEntry {
    pub step: Option<Value>,
    pub status: Option<Value>,
}

impl CodexPlanEntry {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// One historical turn in a Codex `thread/read` or paginated history snapshot.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexHistoricalTurn {
    pub id: Option<Value>,
    pub status: Option<String>,
    pub items: Option<Vec<Value>>,
}

/// Codex thread object (`thread/started` or historical snapshot).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CodexThreadWire {
    pub id: Option<Value>,
    pub name: Option<Value>,
    pub preview: Option<Value>,
    #[serde(rename = "createdAt")]
    pub created_at: Option<Value>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<Value>,
    pub turns: Option<Vec<CodexHistoricalTurn>>,
}

impl CodexThreadWire {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/codex/wire.rs"]
mod unit_tests;
