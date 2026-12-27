//! Typed wire decoders for Agent Client Protocol (ACP) `session/update`
//! notifications, tool content parts, plan entries, and usage frames.
//!
//! Shared across all ACP runtimes so both live normalization and
//! `session/load` history replay decode wire payloads through one typed layer.
use crate::agent::contract::js;
use crate::text;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Deserialize a field so explicit JSON `null` becomes `Some(Value::Null)`
/// while an absent key remains `None` (required by ACP diff `oldText: null`
/// semantics meaning a newly created file).
fn deserialize_present_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

/// Outer ACP `session/update` notification (`{ sessionId, update }`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpSessionUpdateNotification {
    #[serde(rename = "sessionId")]
    pub session_id: Option<Value>,
    pub update: Option<Value>,
}

impl AcpSessionUpdateNotification {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// Nested `resource` object inside an ACP `resource` content block.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpResourceBody {
    pub text: Option<String>,
}

/// Typed ACP content block (`text`, `resource`, `resource_link`, `image`, `audio`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpContentBlock {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: Option<String>,
    pub resource: Option<AcpResourceBody>,
    pub title: Option<Value>,
    pub name: Option<Value>,
    pub uri: Option<Value>,
    #[serde(rename = "mimeType")]
    pub mime_type: Option<Value>,
}

/// Polymorphic ACP `content` wire value: either a structured content block or
/// a raw string fallback.
// Blocks are the usual case; boxing them would allocate for every message.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum AcpContentWire {
    Text(String),
    Block(AcpContentBlock),
}

fn bound_value_text(value: Option<&Value>, limit: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(|raw| text::head16(raw, limit).to_string())
        .unwrap_or_default()
}

fn first_truthy_text(values: &[Option<&Value>], limit: usize) -> String {
    let chosen = values.iter().flatten().copied().find(|v| js::truthy(v));
    bound_value_text(chosen, limit)
}

impl AcpContentWire {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    /// Render content for live or tool output (`include_media = true` renders
    /// `[image: ...]` / `[audio: ...]` markers; `false` matches user-prompt
    /// history replay).
    pub fn render_text(&self, limit: Option<usize>, include_media: bool) -> String {
        let limit = limit.unwrap_or(usize::MAX);
        match self {
            Self::Text(raw) => text::head16(raw, limit).to_string(),
            Self::Block(block) => match block.kind.as_deref() {
                Some("text") => block
                    .text
                    .as_deref()
                    .map(|raw| text::head16(raw, limit).to_string())
                    .unwrap_or_default(),
                Some("resource") => block
                    .resource
                    .as_ref()
                    .and_then(|res| res.text.as_deref())
                    .map(|raw| text::head16(raw, limit).to_string())
                    .unwrap_or_default(),
                Some("resource_link") => first_truthy_text(
                    &[
                        block.title.as_ref(),
                        block.name.as_ref(),
                        block.uri.as_ref(),
                    ],
                    4_096,
                ),
                Some("image") if include_media => {
                    if js::truthy_opt(block.uri.as_ref()) {
                        format!("[image: {}]", bound_value_text(block.uri.as_ref(), 4_096))
                    } else {
                        format!(
                            "[image: {}]",
                            bound_value_text(block.mime_type.as_ref(), 160)
                        )
                    }
                }
                Some("audio") if include_media => format!(
                    "[audio: {}]",
                    bound_value_text(block.mime_type.as_ref(), 160)
                ),
                _ => String::new(),
            },
        }
    }
}

/// One element inside an ACP tool call's `content` array (`content`, `diff`, or `terminal`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpToolContentPart {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub content: Option<Value>,
    #[serde(rename = "terminalId")]
    pub terminal_id: Option<Value>,
    pub path: Option<Value>,
    #[serde(
        default,
        rename = "oldText",
        deserialize_with = "deserialize_present_value"
    )]
    pub old_text: Option<Value>,
    #[serde(rename = "newText")]
    pub new_text: Option<Value>,
}

impl AcpToolContentPart {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// One step in an ACP `plan` update.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpPlanEntry {
    pub content: Option<Value>,
    pub status: Option<String>,
    pub priority: Option<Value>,
}

impl AcpPlanEntry {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// ACP `usage_update` payload fields.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpUsageUpdate {
    pub size: Option<Value>,
    pub used: Option<Value>,
    pub cost: Option<Value>,
}

impl AcpUsageUpdate {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// ACP `session_info_update` payload fields.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpSessionInfoUpdate {
    pub title: Option<Value>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<Value>,
}

impl AcpSessionInfoUpdate {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

/// ACP prompt-completion usage summary (`normalize_acp_prompt_usage`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpPromptUsage {
    #[serde(rename = "inputTokens")]
    pub input_tokens: Option<Value>,
    #[serde(rename = "outputTokens")]
    pub output_tokens: Option<Value>,
    #[serde(rename = "totalTokens")]
    pub total_tokens: Option<Value>,
    #[serde(rename = "cachedReadTokens")]
    pub cached_read_tokens: Option<Value>,
    #[serde(rename = "cachedWriteTokens")]
    pub cached_write_tokens: Option<Value>,
    #[serde(rename = "thoughtTokens")]
    pub thought_tokens: Option<Value>,
}

impl AcpPromptUsage {
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_agent/protocols/acp/wire.rs"]
mod unit_tests;
