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
                .filter(|value| js::truthy(value))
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
mod unit_tests {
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
}
