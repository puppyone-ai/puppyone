//! Interactive approval, structured question, and error-diagnostic payloads
//! for Channel 1 (`AgentSessionPort`).
use serde::{Deserialize, Serialize};

/// One answered question entry in a structured question resolution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuestionAnswerEntry {
    pub question_id: String,
    #[serde(default)]
    pub answers: Vec<String>,
}

/// Structured status/error diagnostic surfaced inside `UnifiedChatConversation`'s
/// shared [`StatusCard`] and expandable `DiagnosticsBlock`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionDiagnostic {
    /// Localized summary key (when known), otherwise `summary` is shown verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_key: Option<String>,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub retryable: bool,
    /// True when the diagnostic should render with blocking emphasis (e.g. HTTP refusal).
    #[serde(default)]
    pub blocking: bool,
}
