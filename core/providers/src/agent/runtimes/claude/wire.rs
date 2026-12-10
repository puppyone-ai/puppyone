//! Typed wire decoders for Claude Code's stream-json and JSONL transcript messages.
//!
//! Decoding incoming Claude payloads through typed serde models prevents silent
//! shape mismatches (such as `message.content` being a plain JSON string for
//! text-only prompts vs. a block array for multimodal prompts and tool results).
use crate::text;
use serde::Deserialize;
use serde_json::Value;

const MAX_CLAUDE_TEXT: usize = 32_768;

/// Synthetic user-role wrapper tags injected by Claude Code CLI into its local
/// JSONL transcript that do not represent human-authored prompts.
const SYNTHETIC_USER_PREFIXES: &[&str] = &[
    "<local-command-caveat>",
    "<local-command-stdout>",
    "<command-name>",
    "<command-message>",
    "<command-args>",
    "<task-notification>",
];

/// Claude API `message.content` wire shape: either a raw string (text-only
/// user prompts) or an array of structured content blocks.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ClaudeMessageContent {
    Text(String),
    Blocks(Vec<ClaudeContentBlock>),
}

/// Content inside a `tool_result` block: either a single string or structured
/// content parts.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ClaudeToolResultContent {
    Text(String),
    Parts(Vec<Value>),
}

/// One structured block inside `message.content` (assistant or user).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClaudeContentBlock {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub text: Option<String>,
    pub thinking: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub input: Option<Value>,
    pub tool_use_id: Option<String>,
    pub content: Option<ClaudeToolResultContent>,
    pub is_error: Option<Value>,
}

/// The nested `message` object on `user` and `assistant` wire frames.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClaudeMessageBody {
    pub id: Option<String>,
    pub role: Option<String>,
    pub content: Option<ClaudeMessageContent>,
}

/// One historical transcript entry returned by Claude's session-messages reader.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClaudeHistoryEntry {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub uuid: Option<String>,
    pub session_id: Option<String>,
    #[serde(rename = "isMeta", default)]
    pub is_meta: bool,
    #[serde(rename = "isCompactSummary", default)]
    pub is_compact_summary: bool,
    pub message: Option<ClaudeMessageBody>,
}

/// Classification of a Claude JSONL history entry for turn reconstruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserHistoryClassification {
    /// Human-authored user prompt text that begins a new turn.
    HumanPrompt(String),
    /// User-role envelope carrying `tool_result` blocks for the active turn.
    ToolResults,
    /// Synthetic, metadata, compaction-summary, or empty user entry to ignore.
    SyntheticOrEmpty,
    /// Non-user entry (`assistant`, `system`, etc.).
    NotUser,
}

fn bound_text(raw: &str) -> String {
    text::head16(raw, MAX_CLAUDE_TEXT).to_string()
}

/// Returns `true` when `raw` is a known Claude CLI synthetic wrapper rather
/// than a human prompt.
pub fn is_synthetic_user_text(raw: &str) -> bool {
    let trimmed = raw.trim();
    SYNTHETIC_USER_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

impl ClaudeHistoryEntry {
    /// Decode a raw JSON value into a typed history entry.
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    /// Classify how this history entry participates in turn reconstruction.
    pub fn classify_user_message(&self) -> UserHistoryClassification {
        if self.kind.as_deref() != Some("user") {
            return UserHistoryClassification::NotUser;
        }
        if self.is_meta || self.is_compact_summary {
            return UserHistoryClassification::SyntheticOrEmpty;
        }
        let Some(content) = self.message.as_ref().and_then(|m| m.content.as_ref()) else {
            return UserHistoryClassification::SyntheticOrEmpty;
        };
        match content {
            ClaudeMessageContent::Text(raw) => {
                if raw.is_empty() || is_synthetic_user_text(raw) {
                    UserHistoryClassification::SyntheticOrEmpty
                } else {
                    UserHistoryClassification::HumanPrompt(bound_text(raw))
                }
            }
            ClaudeMessageContent::Blocks(blocks) => {
                if blocks
                    .iter()
                    .any(|block| block.kind.as_deref() == Some("tool_result"))
                {
                    return UserHistoryClassification::ToolResults;
                }
                let joined = blocks
                    .iter()
                    .filter(|block| block.kind.as_deref() == Some("text"))
                    .map(|block| bound_text(block.text.as_deref().unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join("\n");
                if joined.is_empty() || is_synthetic_user_text(&joined) {
                    UserHistoryClassification::SyntheticOrEmpty
                } else {
                    UserHistoryClassification::HumanPrompt(joined)
                }
            }
        }
    }
}

/// Decode the `message` body of an `assistant` or `user` wire frame.
pub fn decode_message_body(frame: &Value) -> Option<ClaudeMessageBody> {
    frame
        .get("message")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}
