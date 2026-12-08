//! Canonical Agent event envelope, exhaustive event kind enum, typed
//! [`EventPayload`] variants, and typed usage metrics shared across
//! `po-contracts`, `po-agent`, and presentation layers.
use super::super::js::{self, Obj};
use super::super::types::AgentEventView;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::LazyLock;

static EMPTY_PAYLOAD: LazyLock<Value> = LazyLock::new(|| Value::Object(Map::new()));

/// Exhaustive set of canonical Agent event types (`AGENT_EVENT_TYPES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentEventKind {
    #[serde(rename = "session.started")]
    SessionStarted,
    #[serde(rename = "session.resumed")]
    SessionResumed,
    #[serde(rename = "session.updated")]
    SessionUpdated,
    #[serde(rename = "session.closed")]
    SessionClosed,
    #[serde(rename = "turn.started")]
    TurnStarted,
    #[serde(rename = "turn.completed")]
    TurnCompleted,
    #[serde(rename = "turn.failed")]
    TurnFailed,
    #[serde(rename = "turn.interrupted")]
    TurnInterrupted,
    #[serde(rename = "user.message")]
    UserMessage,
    #[serde(rename = "assistant.delta")]
    AssistantDelta,
    #[serde(rename = "assistant.completed")]
    AssistantCompleted,
    #[serde(rename = "reasoning.summary.delta")]
    ReasoningSummaryDelta,
    #[serde(rename = "plan.updated")]
    PlanUpdated,
    #[serde(rename = "tool.started")]
    ToolStarted,
    #[serde(rename = "tool.progress")]
    ToolProgress,
    #[serde(rename = "tool.completed")]
    ToolCompleted,
    #[serde(rename = "command.output.delta")]
    CommandOutputDelta,
    #[serde(rename = "file.change.updated")]
    FileChangeUpdated,
    #[serde(rename = "usage.updated")]
    UsageUpdated,
    #[serde(rename = "approval.requested")]
    ApprovalRequested,
    #[serde(rename = "approval.resolved")]
    ApprovalResolved,
    #[serde(rename = "question.requested")]
    QuestionRequested,
    #[serde(rename = "question.resolved")]
    QuestionResolved,
    #[serde(rename = "provider.notification")]
    ProviderNotification,
    #[serde(rename = "provider.activity")]
    ProviderActivity,
    #[serde(rename = "provider.connection.updated")]
    ProviderConnectionUpdated,
    #[serde(rename = "provider.warning")]
    ProviderWarning,
    #[serde(rename = "provider.error")]
    ProviderError,
}

impl AgentEventKind {
    /// Canonical wire string for this event kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionStarted => "session.started",
            Self::SessionResumed => "session.resumed",
            Self::SessionUpdated => "session.updated",
            Self::SessionClosed => "session.closed",
            Self::TurnStarted => "turn.started",
            Self::TurnCompleted => "turn.completed",
            Self::TurnFailed => "turn.failed",
            Self::TurnInterrupted => "turn.interrupted",
            Self::UserMessage => "user.message",
            Self::AssistantDelta => "assistant.delta",
            Self::AssistantCompleted => "assistant.completed",
            Self::ReasoningSummaryDelta => "reasoning.summary.delta",
            Self::PlanUpdated => "plan.updated",
            Self::ToolStarted => "tool.started",
            Self::ToolProgress => "tool.progress",
            Self::ToolCompleted => "tool.completed",
            Self::CommandOutputDelta => "command.output.delta",
            Self::FileChangeUpdated => "file.change.updated",
            Self::UsageUpdated => "usage.updated",
            Self::ApprovalRequested => "approval.requested",
            Self::ApprovalResolved => "approval.resolved",
            Self::QuestionRequested => "question.requested",
            Self::QuestionResolved => "question.resolved",
            Self::ProviderNotification => "provider.notification",
            Self::ProviderActivity => "provider.activity",
            Self::ProviderConnectionUpdated => "provider.connection.updated",
            Self::ProviderWarning => "provider.warning",
            Self::ProviderError => "provider.error",
        }
    }

    /// Parses a wire event type string into its canonical enum variant.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "session.started" => Some(Self::SessionStarted),
            "session.resumed" => Some(Self::SessionResumed),
            "session.updated" => Some(Self::SessionUpdated),
            "session.closed" => Some(Self::SessionClosed),
            "turn.started" => Some(Self::TurnStarted),
            "turn.completed" => Some(Self::TurnCompleted),
            "turn.failed" => Some(Self::TurnFailed),
            "turn.interrupted" => Some(Self::TurnInterrupted),
            "user.message" => Some(Self::UserMessage),
            "assistant.delta" => Some(Self::AssistantDelta),
            "assistant.completed" => Some(Self::AssistantCompleted),
            "reasoning.summary.delta" => Some(Self::ReasoningSummaryDelta),
            "plan.updated" => Some(Self::PlanUpdated),
            "tool.started" => Some(Self::ToolStarted),
            "tool.progress" => Some(Self::ToolProgress),
            "tool.completed" => Some(Self::ToolCompleted),
            "command.output.delta" => Some(Self::CommandOutputDelta),
            "file.change.updated" => Some(Self::FileChangeUpdated),
            "usage.updated" => Some(Self::UsageUpdated),
            "approval.requested" => Some(Self::ApprovalRequested),
            "approval.resolved" => Some(Self::ApprovalResolved),
            "question.requested" => Some(Self::QuestionRequested),
            "question.resolved" => Some(Self::QuestionResolved),
            "provider.notification" => Some(Self::ProviderNotification),
            "provider.activity" => Some(Self::ProviderActivity),
            "provider.connection.updated" => Some(Self::ProviderConnectionUpdated),
            "provider.warning" => Some(Self::ProviderWarning),
            "provider.error" => Some(Self::ProviderError),
            _ => None,
        }
    }

    /// Whether this event terminates a turn (`completed`, `failed`, or `interrupted`).
    pub const fn is_turn_terminal(self) -> bool {
        matches!(
            self,
            Self::TurnCompleted | Self::TurnFailed | Self::TurnInterrupted
        )
    }

    /// Native terminal outcome name for turn terminal events.
    pub const fn turn_outcome(self) -> Option<&'static str> {
        match self {
            Self::TurnCompleted => Some("completed"),
            Self::TurnFailed => Some("failed"),
            Self::TurnInterrupted => Some("interrupted"),
            _ => None,
        }
    }

    /// Whether this event is a session lifecycle transition.
    pub const fn is_session_lifecycle(self) -> bool {
        matches!(
            self,
            Self::SessionStarted | Self::SessionResumed | Self::SessionUpdated | Self::SessionClosed
        )
    }
}

/// Terminal outcome of a turn, replacing raw string outcomes inside the actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnOutcome {
    Completed,
    Failed,
    Interrupted,
}

impl TurnOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    pub const fn from_event_kind(kind: AgentEventKind) -> Option<Self> {
        match kind {
            AgentEventKind::TurnCompleted => Some(Self::Completed),
            AgentEventKind::TurnFailed => Some(Self::Failed),
            AgentEventKind::TurnInterrupted => Some(Self::Interrupted),
            _ => None,
        }
    }
}

/// Typed payload for `session.started`, `session.resumed`, `session.updated`,
/// and `session.closed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionLifecyclePayload {
    pub title: Option<String>,
    pub status: Option<String>,
    pub raw: Value,
}

/// Typed payload for `turn.started`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnStartedPayload {
    pub prompt: String,
    pub recovery_of_turn_id: Option<String>,
    pub user_message_id: Option<String>,
    pub submission_id: Option<String>,
    pub status: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub restored: bool,
    /// Preserved raw payload for reference displays / prompt mentions projection.
    pub raw: Value,
}

/// Typed payload for `turn.completed`, `turn.failed`, and `turn.interrupted`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnTerminalPayload {
    pub status: Option<String>,
    pub message: Option<String>,
    pub duration_ms: Option<Value>,
    pub restored: bool,
    pub completion_quality: Option<String>,
    pub failure_scope: Option<String>,
    pub failure_code: Option<String>,
    pub retryable: Option<bool>,
    pub transport_health: Option<String>,
    pub diagnostic: Option<String>,
    pub raw: Value,
}

/// Typed payload for `user.message`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserMessagePayload {
    pub text: String,
    pub client_user_message_id: Option<String>,
    pub user_message_id: Option<String>,
    pub submission_id: Option<String>,
    pub restored: bool,
    pub raw: Value,
}

/// Typed payload for `assistant.delta` and `assistant.completed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssistantTextPayload {
    pub delta: String,
    pub text: String,
    pub streaming: Option<bool>,
    pub update_mode: Option<String>,
    pub truncated: bool,
    pub restored: bool,
    pub raw: Value,
}

/// Typed payload for `reasoning.summary.delta`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReasoningSummaryPayload {
    pub delta: String,
    pub text: String,
    pub summary_index: Option<i64>,
    pub completed: bool,
    pub boundary: bool,
    pub update_mode: Option<String>,
    pub truncated: bool,
    pub restored: bool,
    pub raw: Value,
}

/// Typed payload for `plan.updated`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanUpdatedPayload {
    pub text: String,
    pub explanation: Option<String>,
    pub completed: bool,
    pub streaming: Option<bool>,
    pub update_mode: Option<String>,
    pub truncated: bool,
    pub restored: bool,
    pub raw: Value,
}

/// Typed payload for `tool.started`, `tool.progress`, and `tool.completed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolActivityPayload {
    pub kind: Option<String>,
    pub tool: Option<String>,
    pub label: String,
    pub status: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub path: Option<String>,
    pub input: Option<Value>,
    pub result: Option<Value>,
    pub output_preview: Option<String>,
    pub restored: bool,
    pub raw: Value,
}

impl ToolActivityPayload {
    /// Canonical display activity kind (`"command"`, `"file-change"`, or `"tool"`).
    pub fn display_kind(&self) -> &'static str {
        match self.kind.as_deref() {
            Some("command") => "command",
            Some("file-change") => "file-change",
            _ => "tool",
        }
    }
}

/// Typed payload for `command.output.delta`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommandOutputPayload {
    pub delta: String,
    pub update_mode: Option<String>,
    pub raw: Value,
}

impl CommandOutputPayload {
    pub fn is_replace(&self) -> bool {
        self.update_mode.as_deref() == Some("replace")
    }
}

/// Typed payload for `file.change.updated`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileChangePayload {
    pub status: Option<String>,
    pub raw: Value,
}

/// Typed payload for `approval.requested`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApprovalRequestedPayload {
    pub request_id: String,
    pub kind: Option<String>,
    pub title: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub grant_root: Option<String>,
    pub reason: Option<String>,
    pub policy_change_requested: bool,
    pub raw: Value,
}

impl ApprovalRequestedPayload {
    pub fn display_kind(&self) -> &'static str {
        if self.kind.as_deref() == Some("file-change") {
            "file-change"
        } else {
            "command"
        }
    }
}

/// Typed payload for `approval.resolved`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApprovalResolvedPayload {
    pub request_id: String,
    pub decision: Option<String>,
    pub reason: Option<String>,
    pub raw: Value,
}

/// Typed payload for `question.requested`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionRequestedPayload {
    pub request_id: String,
    pub raw: Value,
}

/// Typed payload for `question.resolved`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionResolvedPayload {
    pub request_id: String,
    pub rejected: Option<bool>,
    pub reason: Option<String>,
    pub raw: Value,
}

/// Typed payload for `provider.notification` and `provider.activity`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderActivityPayload {
    pub category: Option<String>,
    pub severity: Option<String>,
    pub source: Option<String>,
    pub label: Option<String>,
    pub status: Option<String>,
    pub raw: Value,
}

/// Typed payload for `provider.connection.updated`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderConnectionPayload {
    pub scope: Option<String>,
    pub request_id: Option<String>,
    pub recovery_id: Option<String>,
    pub state: Option<String>,
    pub message: Option<String>,
    pub attempt: Option<Value>,
    pub max_attempts: Option<Value>,
    pub max_retries: Option<Value>,
    pub raw: Value,
}

impl ProviderConnectionPayload {
    pub fn is_transport_scope(&self) -> bool {
        self.scope.as_deref() == Some("transport")
    }

    pub fn effective_max_attempts(&self) -> Option<&Value> {
        self.max_attempts
            .as_ref()
            .filter(|v| !v.is_null())
            .or(self.max_retries.as_ref())
    }
}

/// Typed payload for `provider.warning` and `provider.error`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderDiagnosticPayload {
    pub code: Option<String>,
    pub stage: Option<String>,
    pub source: Option<String>,
    pub recoverable: Option<bool>,
    pub diagnostic: Option<String>,
    pub raw: Value,
}

/// Exhaustive strongly-typed payload enum matching every [`AgentEventKind`].
#[derive(Clone, Debug, PartialEq)]
pub enum EventPayload {
    SessionStarted(SessionLifecyclePayload),
    SessionResumed(SessionLifecyclePayload),
    SessionUpdated(SessionLifecyclePayload),
    SessionClosed(SessionLifecyclePayload),
    TurnStarted(TurnStartedPayload),
    TurnCompleted(TurnTerminalPayload),
    TurnFailed(TurnTerminalPayload),
    TurnInterrupted(TurnTerminalPayload),
    UserMessage(UserMessagePayload),
    AssistantDelta(AssistantTextPayload),
    AssistantCompleted(AssistantTextPayload),
    ReasoningSummaryDelta(ReasoningSummaryPayload),
    PlanUpdated(PlanUpdatedPayload),
    ToolStarted(ToolActivityPayload),
    ToolProgress(ToolActivityPayload),
    ToolCompleted(ToolActivityPayload),
    CommandOutputDelta(CommandOutputPayload),
    FileChangeUpdated(FileChangePayload),
    /// Boxed: usage is by far the largest payload and keeps the enum small.
    UsageUpdated(Box<UsageMetrics>),
    ApprovalRequested(ApprovalRequestedPayload),
    ApprovalResolved(ApprovalResolvedPayload),
    QuestionRequested(QuestionRequestedPayload),
    QuestionResolved(QuestionResolvedPayload),
    ProviderNotification(ProviderActivityPayload),
    ProviderActivity(ProviderActivityPayload),
    ProviderConnectionUpdated(ProviderConnectionPayload),
    ProviderWarning(ProviderDiagnosticPayload),
    ProviderError(ProviderDiagnosticPayload),
}

fn opt_str(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn opt_non_empty_str(payload: &Value, key: &str) -> Option<String> {
    opt_str(payload, key).filter(|s| !s.is_empty())
}

fn str_or_empty(payload: &Value, key: &str) -> String {
    js::str_or_empty(payload.get(key)).to_string()
}

fn object_or_empty(payload: &Value) -> Value {
    if payload.is_object() {
        payload.clone()
    } else {
        Value::Object(Map::new())
    }
}

impl EventPayload {
    /// Returns the canonical [`AgentEventKind`] corresponding to this payload variant.
    pub const fn kind(&self) -> AgentEventKind {
        match self {
            Self::SessionStarted(_) => AgentEventKind::SessionStarted,
            Self::SessionResumed(_) => AgentEventKind::SessionResumed,
            Self::SessionUpdated(_) => AgentEventKind::SessionUpdated,
            Self::SessionClosed(_) => AgentEventKind::SessionClosed,
            Self::TurnStarted(_) => AgentEventKind::TurnStarted,
            Self::TurnCompleted(_) => AgentEventKind::TurnCompleted,
            Self::TurnFailed(_) => AgentEventKind::TurnFailed,
            Self::TurnInterrupted(_) => AgentEventKind::TurnInterrupted,
            Self::UserMessage(_) => AgentEventKind::UserMessage,
            Self::AssistantDelta(_) => AgentEventKind::AssistantDelta,
            Self::AssistantCompleted(_) => AgentEventKind::AssistantCompleted,
            Self::ReasoningSummaryDelta(_) => AgentEventKind::ReasoningSummaryDelta,
            Self::PlanUpdated(_) => AgentEventKind::PlanUpdated,
            Self::ToolStarted(_) => AgentEventKind::ToolStarted,
            Self::ToolProgress(_) => AgentEventKind::ToolProgress,
            Self::ToolCompleted(_) => AgentEventKind::ToolCompleted,
            Self::CommandOutputDelta(_) => AgentEventKind::CommandOutputDelta,
            Self::FileChangeUpdated(_) => AgentEventKind::FileChangeUpdated,
            Self::UsageUpdated(_) => AgentEventKind::UsageUpdated,
            Self::ApprovalRequested(_) => AgentEventKind::ApprovalRequested,
            Self::ApprovalResolved(_) => AgentEventKind::ApprovalResolved,
            Self::QuestionRequested(_) => AgentEventKind::QuestionRequested,
            Self::QuestionResolved(_) => AgentEventKind::QuestionResolved,
            Self::ProviderNotification(_) => AgentEventKind::ProviderNotification,
            Self::ProviderActivity(_) => AgentEventKind::ProviderActivity,
            Self::ProviderConnectionUpdated(_) => AgentEventKind::ProviderConnectionUpdated,
            Self::ProviderWarning(_) => AgentEventKind::ProviderWarning,
            Self::ProviderError(_) => AgentEventKind::ProviderError,
        }
    }

    /// Decodes a raw JSON payload into its strongly-typed [`EventPayload`] variant.
    pub fn from_kind_and_value(kind: AgentEventKind, payload: &Value) -> Self {
        let raw = object_or_empty(payload);
        let session_lifecycle = || SessionLifecyclePayload {
            title: opt_non_empty_str(&raw, "title"),
            status: opt_non_empty_str(&raw, "status"),
            raw: raw.clone(),
        };
        let turn_terminal = || TurnTerminalPayload {
            status: opt_non_empty_str(&raw, "status"),
            message: opt_non_empty_str(&raw, "message"),
            duration_ms: raw.get("durationMs").filter(|v| !v.is_null()).cloned(),
            restored: js::truthy_opt(raw.get("restored")),
            completion_quality: opt_non_empty_str(&raw, "completionQuality"),
            failure_scope: opt_non_empty_str(&raw, "failureScope"),
            failure_code: opt_non_empty_str(&raw, "failureCode"),
            retryable: raw.get("retryable").and_then(Value::as_bool),
            transport_health: opt_non_empty_str(&raw, "transportHealth"),
            diagnostic: opt_non_empty_str(&raw, "diagnostic"),
            raw: raw.clone(),
        };
        let assistant_text = || AssistantTextPayload {
            delta: str_or_empty(&raw, "delta"),
            text: str_or_empty(&raw, "text"),
            streaming: raw.get("streaming").and_then(Value::as_bool),
            update_mode: opt_non_empty_str(&raw, "updateMode"),
            truncated: js::truthy_opt(raw.get("truncated")),
            restored: js::truthy_opt(raw.get("restored")),
            raw: raw.clone(),
        };
        let tool_activity = || ToolActivityPayload {
            kind: opt_non_empty_str(&raw, "kind"),
            tool: opt_non_empty_str(&raw, "tool"),
            label: str_or_empty(&raw, "label"),
            status: opt_non_empty_str(&raw, "status"),
            command: opt_non_empty_str(&raw, "command"),
            cwd: opt_non_empty_str(&raw, "cwd"),
            path: opt_non_empty_str(&raw, "path"),
            input: raw.get("input").cloned(),
            result: raw.get("result").cloned(),
            output_preview: opt_str(&raw, "outputPreview"),
            restored: js::truthy_opt(raw.get("restored")),
            raw: raw.clone(),
        };
        let provider_activity = || ProviderActivityPayload {
            category: opt_non_empty_str(&raw, "category"),
            severity: opt_non_empty_str(&raw, "severity"),
            source: opt_non_empty_str(&raw, "source"),
            label: opt_non_empty_str(&raw, "label"),
            status: opt_non_empty_str(&raw, "status"),
            raw: raw.clone(),
        };
        let provider_diagnostic = || ProviderDiagnosticPayload {
            code: opt_non_empty_str(&raw, "code"),
            stage: opt_non_empty_str(&raw, "stage"),
            source: opt_non_empty_str(&raw, "source"),
            recoverable: raw.get("recoverable").and_then(Value::as_bool),
            diagnostic: opt_non_empty_str(&raw, "diagnostic"),
            raw: raw.clone(),
        };
        match kind {
            AgentEventKind::SessionStarted => Self::SessionStarted(session_lifecycle()),
            AgentEventKind::SessionResumed => Self::SessionResumed(session_lifecycle()),
            AgentEventKind::SessionUpdated => Self::SessionUpdated(session_lifecycle()),
            AgentEventKind::SessionClosed => Self::SessionClosed(session_lifecycle()),
            AgentEventKind::TurnStarted => Self::TurnStarted(TurnStartedPayload {
                prompt: str_or_empty(&raw, "prompt"),
                recovery_of_turn_id: opt_non_empty_str(&raw, "recoveryOfTurnId"),
                user_message_id: opt_str(&raw, "userMessageId"),
                submission_id: opt_non_empty_str(&raw, "submissionId"),
                status: opt_non_empty_str(&raw, "status"),
                model: opt_non_empty_str(&raw, "model"),
                effort: opt_non_empty_str(&raw, "effort"),
                mode: opt_non_empty_str(&raw, "mode"),
                restored: js::truthy_opt(raw.get("restored")),
                raw,
            }),
            AgentEventKind::TurnCompleted => Self::TurnCompleted(turn_terminal()),
            AgentEventKind::TurnFailed => Self::TurnFailed(turn_terminal()),
            AgentEventKind::TurnInterrupted => Self::TurnInterrupted(turn_terminal()),
            AgentEventKind::UserMessage => Self::UserMessage(UserMessagePayload {
                text: str_or_empty(&raw, "text"),
                client_user_message_id: opt_str(&raw, "clientUserMessageId"),
                user_message_id: opt_str(&raw, "userMessageId"),
                submission_id: opt_non_empty_str(&raw, "submissionId"),
                restored: js::truthy_opt(raw.get("restored")),
                raw,
            }),
            AgentEventKind::AssistantDelta => Self::AssistantDelta(assistant_text()),
            AgentEventKind::AssistantCompleted => Self::AssistantCompleted(assistant_text()),
            AgentEventKind::ReasoningSummaryDelta => {
                Self::ReasoningSummaryDelta(ReasoningSummaryPayload {
                    delta: str_or_empty(&raw, "delta"),
                    text: str_or_empty(&raw, "text"),
                    summary_index: raw.get("summaryIndex").and_then(js::safe_integer),
                    completed: js::truthy_opt(raw.get("completed")),
                    boundary: js::truthy_opt(raw.get("boundary")),
                    update_mode: opt_non_empty_str(&raw, "updateMode"),
                    truncated: js::truthy_opt(raw.get("truncated")),
                    restored: js::truthy_opt(raw.get("restored")),
                    raw,
                })
            }
            AgentEventKind::PlanUpdated => Self::PlanUpdated(PlanUpdatedPayload {
                text: str_or_empty(&raw, "text"),
                explanation: opt_non_empty_str(&raw, "explanation"),
                completed: js::truthy_opt(raw.get("completed")),
                streaming: raw.get("streaming").and_then(Value::as_bool),
                update_mode: opt_non_empty_str(&raw, "updateMode"),
                truncated: js::truthy_opt(raw.get("truncated")),
                restored: js::truthy_opt(raw.get("restored")),
                raw,
            }),
            AgentEventKind::ToolStarted => Self::ToolStarted(tool_activity()),
            AgentEventKind::ToolProgress => Self::ToolProgress(tool_activity()),
            AgentEventKind::ToolCompleted => Self::ToolCompleted(tool_activity()),
            AgentEventKind::CommandOutputDelta => {
                Self::CommandOutputDelta(CommandOutputPayload {
                    delta: str_or_empty(&raw, "delta"),
                    update_mode: opt_non_empty_str(&raw, "updateMode"),
                    raw,
                })
            }
            AgentEventKind::FileChangeUpdated => Self::FileChangeUpdated(FileChangePayload {
                status: opt_non_empty_str(&raw, "status"),
                raw,
            }),
            AgentEventKind::UsageUpdated => Self::UsageUpdated(Box::new(UsageMetrics::from_payload(&raw))),
            AgentEventKind::ApprovalRequested => {
                let policy_change_requested =
                    js::truthy_opt(raw.get("proposedExecpolicyAmendment"))
                        || raw
                            .get("proposedNetworkPolicyAmendments")
                            .and_then(Value::as_array)
                            .is_some_and(|entries| !entries.is_empty());
                Self::ApprovalRequested(ApprovalRequestedPayload {
                    request_id: str_or_empty(&raw, "requestId"),
                    kind: opt_non_empty_str(&raw, "kind"),
                    title: str_or_empty(&raw, "title"),
                    command: opt_non_empty_str(&raw, "command"),
                    cwd: opt_non_empty_str(&raw, "cwd"),
                    grant_root: opt_non_empty_str(&raw, "grantRoot"),
                    reason: opt_non_empty_str(&raw, "reason"),
                    policy_change_requested,
                    raw,
                })
            }
            AgentEventKind::ApprovalResolved => {
                Self::ApprovalResolved(ApprovalResolvedPayload {
                    request_id: str_or_empty(&raw, "requestId"),
                    decision: opt_non_empty_str(&raw, "decision"),
                    reason: opt_non_empty_str(&raw, "reason"),
                    raw,
                })
            }
            AgentEventKind::QuestionRequested => {
                Self::QuestionRequested(QuestionRequestedPayload {
                    request_id: str_or_empty(&raw, "requestId"),
                    raw,
                })
            }
            AgentEventKind::QuestionResolved => {
                Self::QuestionResolved(QuestionResolvedPayload {
                    request_id: str_or_empty(&raw, "requestId"),
                    rejected: raw.get("rejected").and_then(Value::as_bool),
                    reason: opt_non_empty_str(&raw, "reason"),
                    raw,
                })
            }
            AgentEventKind::ProviderNotification => {
                Self::ProviderNotification(provider_activity())
            }
            AgentEventKind::ProviderActivity => Self::ProviderActivity(provider_activity()),
            AgentEventKind::ProviderConnectionUpdated => {
                Self::ProviderConnectionUpdated(ProviderConnectionPayload {
                    scope: opt_non_empty_str(&raw, "scope"),
                    request_id: opt_non_empty_str(&raw, "requestId"),
                    recovery_id: opt_non_empty_str(&raw, "recoveryId"),
                    state: opt_non_empty_str(&raw, "state"),
                    message: opt_non_empty_str(&raw, "message"),
                    attempt: raw.get("attempt").cloned(),
                    max_attempts: raw.get("maxAttempts").cloned(),
                    max_retries: raw.get("maxRetries").cloned(),
                    raw,
                })
            }
            AgentEventKind::ProviderWarning => Self::ProviderWarning(provider_diagnostic()),
            AgentEventKind::ProviderError => Self::ProviderError(provider_diagnostic()),
        }
    }

    /// Serializes this typed payload into a canonical JSON payload object.
    pub fn to_value(&self) -> Value {
        match self {
            Self::SessionStarted(p)
            | Self::SessionResumed(p)
            | Self::SessionUpdated(p)
            | Self::SessionClosed(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("title", p.title.clone())
                        .opt("status", p.status.clone())
                        .build()
                }
            }
            Self::TurnStarted(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    let mut obj = Obj::new()
                        .opt("status", p.status.clone())
                        .opt("prompt", (!p.prompt.is_empty()).then(|| p.prompt.clone()))
                        .opt("recoveryOfTurnId", p.recovery_of_turn_id.clone())
                        .opt("userMessageId", p.user_message_id.clone())
                        .opt("submissionId", p.submission_id.clone())
                        .opt("model", p.model.clone())
                        .opt("effort", p.effort.clone())
                        .opt("mode", p.mode.clone());
                    if p.restored {
                        obj = obj.set("restored", true);
                    }
                    obj.build()
                }
            }
            Self::TurnCompleted(p) | Self::TurnFailed(p) | Self::TurnInterrupted(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    let mut obj = Obj::new()
                        .opt("status", p.status.clone())
                        .opt("message", p.message.clone())
                        .opt("durationMs", p.duration_ms.clone())
                        .opt("completionQuality", p.completion_quality.clone())
                        .opt("failureScope", p.failure_scope.clone())
                        .opt("failureCode", p.failure_code.clone())
                        .opt("retryable", p.retryable)
                        .opt("transportHealth", p.transport_health.clone())
                        .opt("diagnostic", p.diagnostic.clone());
                    if p.restored {
                        obj = obj.set("restored", true);
                    }
                    obj.build()
                }
            }
            Self::UserMessage(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    let mut obj = Obj::new()
                        .set("text", p.text.as_str())
                        .opt("clientUserMessageId", p.client_user_message_id.clone())
                        .opt("userMessageId", p.user_message_id.clone())
                        .opt("submissionId", p.submission_id.clone());
                    if p.restored {
                        obj = obj.set("restored", true);
                    }
                    obj.build()
                }
            }
            Self::AssistantDelta(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("delta", p.delta.as_str())
                        .opt("updateMode", p.update_mode.clone())
                        .build()
                }
            }
            Self::AssistantCompleted(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("text", p.text.as_str())
                        .opt("updateMode", p.update_mode.clone())
                        .build()
                }
            }
            Self::ReasoningSummaryDelta(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    let mut obj = Obj::new()
                        .set("delta", p.delta.as_str())
                        .opt("summaryIndex", p.summary_index)
                        .opt("updateMode", p.update_mode.clone());
                    if p.boundary {
                        obj = obj.set("boundary", true);
                    }
                    if p.completed {
                        obj = obj.set("completed", true);
                    }
                    obj.build()
                }
            }
            Self::PlanUpdated(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("text", (!p.text.is_empty()).then(|| p.text.clone()))
                        .opt("explanation", p.explanation.clone())
                        .build()
                }
            }
            Self::ToolStarted(p) | Self::ToolProgress(p) | Self::ToolCompleted(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("kind", p.kind.clone())
                        .opt("tool", p.tool.clone())
                        .opt("label", (!p.label.is_empty()).then(|| p.label.clone()))
                        .opt("status", p.status.clone())
                        .opt("command", p.command.clone())
                        .opt("cwd", p.cwd.clone())
                        .opt("path", p.path.clone())
                        .opt("input", p.input.clone())
                        .opt("result", p.result.clone())
                        .opt("outputPreview", p.output_preview.clone())
                        .build()
                }
            }
            Self::CommandOutputDelta(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("delta", p.delta.as_str())
                        .opt("updateMode", p.update_mode.clone())
                        .build()
                }
            }
            Self::FileChangeUpdated(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new().opt("status", p.status.clone()).build()
                }
            }
            Self::UsageUpdated(usage) => usage.to_value(),
            Self::ApprovalRequested(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("requestId", p.request_id.as_str())
                        .opt("kind", p.kind.clone())
                        .set("title", p.title.as_str())
                        .opt("command", p.command.clone())
                        .opt("cwd", p.cwd.clone())
                        .opt("grantRoot", p.grant_root.clone())
                        .opt("reason", p.reason.clone())
                        .build()
                }
            }
            Self::ApprovalResolved(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("requestId", p.request_id.as_str())
                        .opt("decision", p.decision.clone())
                        .opt("reason", p.reason.clone())
                        .build()
                }
            }
            Self::QuestionRequested(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new().set("requestId", p.request_id.as_str()).build()
                }
            }
            Self::QuestionResolved(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .set("requestId", p.request_id.as_str())
                        .opt("rejected", p.rejected)
                        .opt("reason", p.reason.clone())
                        .build()
                }
            }
            Self::ProviderNotification(p) | Self::ProviderActivity(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("category", p.category.clone())
                        .opt("severity", p.severity.clone())
                        .opt("source", p.source.clone())
                        .opt("label", p.label.clone())
                        .opt("status", p.status.clone())
                        .build()
                }
            }
            Self::ProviderConnectionUpdated(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("scope", p.scope.clone())
                        .opt("requestId", p.request_id.clone())
                        .opt("recoveryId", p.recovery_id.clone())
                        .opt("state", p.state.clone())
                        .opt("message", p.message.clone())
                        .opt("attempt", p.attempt.clone())
                        .opt("maxAttempts", p.max_attempts.clone())
                        .opt("maxRetries", p.max_retries.clone())
                        .build()
                }
            }
            Self::ProviderWarning(p) | Self::ProviderError(p) => {
                if p.raw.is_object() && !p.raw.as_object().is_some_and(Map::is_empty) {
                    p.raw.clone()
                } else {
                    Obj::new()
                        .opt("code", p.code.clone())
                        .opt("stage", p.stage.clone())
                        .opt("source", p.source.clone())
                        .opt("recoverable", p.recoverable)
                        .opt("diagnostic", p.diagnostic.clone())
                        .build()
                }
            }
        }
    }
}

/// Typed event produced by a provider runtime adapter before the session actor
/// assigns `sequence`, `sessionId`, `runtimeId`, and `emittedAt`.
#[derive(Clone, Debug, PartialEq)]
pub struct NormalizedAdapterEvent {
    pub kind: AgentEventKind,
    pub provider_session_id: Option<String>,
    pub turn_id: Option<String>,
    pub item_id: Option<String>,
    pub payload: EventPayload,
}

impl NormalizedAdapterEvent {
    pub fn new(
        provider_session_id: Option<String>,
        turn_id: Option<String>,
        item_id: Option<String>,
        payload: EventPayload,
    ) -> Self {
        Self {
            kind: payload.kind(),
            provider_session_id,
            turn_id,
            item_id,
            payload,
        }
    }

    /// Decodes a raw adapter event JSON object into a typed [`NormalizedAdapterEvent`].
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let raw_kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| "NormalizedAdapterEvent is missing a string `type`".to_string())?;
        let kind = AgentEventKind::parse(raw_kind)
            .ok_or_else(|| format!("Unknown AgentEventKind: {raw_kind}"))?;
        let opt = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let payload = EventPayload::from_kind_and_value(
            kind,
            value.get("payload").unwrap_or(&EMPTY_PAYLOAD),
        );
        Ok(Self {
            kind,
            provider_session_id: opt("providerSessionId"),
            turn_id: opt("turnId"),
            item_id: opt("itemId"),
            payload,
        })
    }

    /// Serializes this adapter event to the wire JSON shape accepted by the journal.
    pub fn to_value(&self) -> Value {
        Obj::new()
            .set("type", self.kind.as_str())
            .set("providerSessionId", self.provider_session_id.clone())
            .set("turnId", self.turn_id.clone())
            .set("itemId", self.item_id.clone())
            .set("payload", self.payload.to_value())
            .build()
    }
}

/// Typed canonical Agent event envelope committed by the Agent session actor.
///
/// Wire field order matches `create_agent_event_envelope` 1-to-1 so JSON
/// round-trips are completely lossless.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    #[serde(default = "default_schema_version", alias = "version")]
    pub schema_version: u32,
    pub sequence: i64,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default)]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub emitted_at: String,
    #[serde(rename = "type")]
    pub kind: AgentEventKind,
    #[serde(default = "empty_payload")]
    pub payload: Value,
}

fn default_schema_version() -> u32 {
    1
}

fn empty_payload() -> Value {
    Value::Object(Map::new())
}

impl AgentEvent {
    /// Decodes a canonical JSON envelope into a typed [`AgentEvent`].
    pub fn from_value(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone()).map_err(|error| error.to_string())
    }

    /// Serializes this typed event back to its canonical wire JSON value.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("AgentEvent is always JSON-serializable")
    }

    /// Decodes `self.payload` into its strongly-typed [`EventPayload`] variant.
    pub fn typed_payload(&self) -> EventPayload {
        EventPayload::from_kind_and_value(self.kind, self.payload())
    }

    /// Decodes usage metrics when this event carries `usage.updated`.
    pub fn usage(&self) -> Option<UsageMetrics> {
        (self.kind == AgentEventKind::UsageUpdated)
            .then(|| UsageMetrics::from_payload(&self.payload))
    }

    /// Native terminal outcome if this event terminates a turn.
    pub const fn turn_outcome(&self) -> Option<TurnOutcome> {
        TurnOutcome::from_event_kind(self.kind)
    }
}

impl AgentEventView for AgentEvent {
    fn event_type(&self) -> &str {
        self.kind.as_str()
    }
    fn sequence(&self) -> i64 {
        self.sequence
    }
    fn turn_id(&self) -> Option<&str> {
        self.turn_id.as_deref()
    }
    fn item_id(&self) -> Option<&str> {
        self.item_id.as_deref()
    }
    fn payload(&self) -> &Value {
        if self.payload.is_object() {
            &self.payload
        } else {
            &EMPTY_PAYLOAD
        }
    }
    fn field(&self, key: &str) -> Option<&Value> {
        self.payload().get(key)
    }
    fn text(&self, key: &str) -> &str {
        js::str_or_empty(self.field(key))
    }
    fn turn_value(&self) -> Value {
        self.turn_id.as_deref().map_or(Value::Null, Value::from)
    }
    fn item_value(&self) -> Value {
        self.item_id.as_deref().map_or(Value::Null, Value::from)
    }
}

/// Context window usage reported either as a scalar token limit or as a
/// structured `{ size, used }` object (ACP `usage_update`).
#[derive(Clone, Debug, PartialEq)]
pub enum ContextWindowUsage {
    Scalar(Value),
    Structured {
        size: Option<Value>,
        used: Option<Value>,
    },
}

/// Typed, bounded projection of `usage.updated` payload metrics across all
/// providers (Claude, Codex, ACP, Pi).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageMetrics {
    pub input_tokens: Option<Value>,
    pub output_tokens: Option<Value>,
    pub total_tokens: Option<Value>,
    pub cached_tokens: Option<Value>,
    pub cost: Option<Value>,
    pub context_window: Option<ContextWindowUsage>,
    pub tokens: Option<Value>,
    pub token_usage: Option<Map<String, Value>>,
}

fn finite_number_value(value: Option<&Value>) -> Option<Value> {
    value
        .filter(|v| js::finite_number(v).is_some())
        .cloned()
}

fn bounded_number_map(map: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for (key, value) in map.iter().take(24) {
        if js::finite_number(value).is_some() {
            out.insert(key.clone(), value.clone());
        } else if let Some(nested) = value.as_object()
            && let Some(clean) = bounded_number_map(nested)
        {
            out.insert(key.clone(), Value::Object(clean));
        }
    }
    (!out.is_empty()).then_some(out)
}

impl UsageMetrics {
    /// Extracts bounded, validated usage fields from a `usage.updated` payload.
    pub fn from_payload(payload: &Value) -> Self {
        let context_window = match payload.get("contextWindow") {
            Some(value) if js::finite_number(value).is_some() => {
                Some(ContextWindowUsage::Scalar(value.clone()))
            }
            Some(Value::Object(map)) => {
                let size = finite_number_value(map.get("size"));
                let used = finite_number_value(map.get("used"));
                (size.is_some() || used.is_some())
                    .then_some(ContextWindowUsage::Structured { size, used })
            }
            _ => None,
        };
        let cost = match payload.get("cost") {
            Some(value) if js::finite_number(value).is_some() => Some(value.clone()),
            Some(Value::Object(map)) => {
                let mut clean = Map::new();
                if let Some(amount) = finite_number_value(map.get("amount")) {
                    clean.insert("amount".into(), amount);
                }
                if let Some(currency) = map.get("currency").and_then(Value::as_str)
                    && !currency.is_empty()
                {
                    clean.insert("currency".into(), Value::from(currency));
                }
                (!clean.is_empty()).then_some(Value::Object(clean))
            }
            _ => None,
        };
        let token_usage = payload
            .get("tokenUsage")
            .and_then(Value::as_object)
            .and_then(bounded_number_map);
        Self {
            input_tokens: finite_number_value(payload.get("inputTokens")),
            output_tokens: finite_number_value(payload.get("outputTokens")),
            total_tokens: finite_number_value(payload.get("totalTokens")),
            cached_tokens: finite_number_value(payload.get("cachedTokens")),
            cost,
            context_window,
            tokens: finite_number_value(payload.get("tokens")),
            token_usage,
        }
    }

    /// Serializes populated usage fields into the wire display object.
    pub fn to_value(&self) -> Value {
        let mut usage = Map::new();
        if let Some(v) = &self.input_tokens {
            usage.insert("inputTokens".into(), v.clone());
        }
        if let Some(v) = &self.output_tokens {
            usage.insert("outputTokens".into(), v.clone());
        }
        if let Some(v) = &self.total_tokens {
            usage.insert("totalTokens".into(), v.clone());
        }
        if let Some(v) = &self.cached_tokens {
            usage.insert("cachedTokens".into(), v.clone());
        }
        if let Some(v) = &self.cost {
            usage.insert("cost".into(), v.clone());
        }
        if let Some(window) = &self.context_window {
            match window {
                ContextWindowUsage::Scalar(v) => {
                    usage.insert("contextWindow".into(), v.clone());
                }
                ContextWindowUsage::Structured { size, used } => {
                    let mut obj = Map::new();
                    if let Some(size) = size {
                        obj.insert("size".into(), size.clone());
                    }
                    if let Some(used) = used {
                        obj.insert("used".into(), used.clone());
                    }
                    usage.insert("contextWindow".into(), Value::Object(obj));
                }
            }
        }
        if let Some(v) = &self.tokens {
            usage.insert("tokens".into(), v.clone());
        }
        if let Some(v) = &self.token_usage {
            usage.insert("tokenUsage".into(), Value::Object(v.clone()));
        }
        Value::Object(usage)
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::contract::constants::AGENT_EVENT_TYPES;
    use serde_json::json;

    #[test]
    fn event_kind_and_payload_cover_every_canonical_agent_event_type() {
        for &raw in AGENT_EVENT_TYPES {
            let kind = AgentEventKind::parse(raw)
                .unwrap_or_else(|| panic!("missing AgentEventKind variant for {raw}"));
            assert_eq!(kind.as_str(), raw);
            let serialized = serde_json::to_value(kind).unwrap();
            assert_eq!(serialized, Value::from(raw));
            let parsed: AgentEventKind = serde_json::from_value(serialized).unwrap();
            assert_eq!(parsed, kind);
            let payload = EventPayload::from_kind_and_value(kind, &json!({}));
            assert_eq!(payload.kind(), kind);
        }
        assert!(AgentEventKind::parse("unknown.event").is_none());
    }

    #[test]
    fn agent_event_round_trips_canonical_envelope_and_decodes_typed_payloads() {
        let raw = json!({
            "schemaVersion": 1,
            "sequence": 7,
            "sessionId": "session-1",
            "runtimeId": "claude",
            "provider": "claude",
            "providerSessionId": "native-1",
            "turnId": "turn-1",
            "itemId": "item-1",
            "emittedAt": "2026-12-02T00:00:00.000Z",
            "type": "usage.updated",
            "payload": {
                "inputTokens": 100,
                "outputTokens": 25,
                "totalTokens": 125,
                "cost": 0.02,
            },
        });
        let event = AgentEvent::from_value(&raw).unwrap();
        assert_eq!(event.kind, AgentEventKind::UsageUpdated);
        assert_eq!(event.event_type(), "usage.updated");
        assert_eq!(event.sequence(), 7);
        assert_eq!(event.turn_id(), Some("turn-1"));
        assert_eq!(event.item_id(), Some("item-1"));
        assert_eq!(
            event.usage().unwrap().to_value(),
            json!({ "inputTokens": 100, "outputTokens": 25, "totalTokens": 125, "cost": 0.02 })
        );
        assert!(matches!(event.typed_payload(), EventPayload::UsageUpdated(_)));
        assert_eq!(event.to_value(), raw);

        let unknown = json!({
            "schemaVersion": 1,
            "sequence": 8,
            "type": "not.a.real.event",
            "payload": {},
        });
        assert!(AgentEvent::from_value(&unknown).is_err());
    }

    #[test]
    fn typed_payloads_extract_structured_fields_for_approvals_commands_and_connections() {
        let approval = EventPayload::from_kind_and_value(
            AgentEventKind::ApprovalRequested,
            &json!({
                "requestId": "req-1",
                "kind": "file-change",
                "title": "Write config",
                "proposedNetworkPolicyAmendments": [{ "host": "api.example.com" }],
            }),
        );
        match approval {
            EventPayload::ApprovalRequested(p) => {
                assert_eq!(p.request_id, "req-1");
                assert_eq!(p.display_kind(), "file-change");
                assert!(p.policy_change_requested);
            }
            other => panic!("unexpected payload: {other:?}"),
        }

        let cmd = EventPayload::from_kind_and_value(
            AgentEventKind::CommandOutputDelta,
            &json!({ "delta": "ok\n", "updateMode": "replace" }),
        );
        match cmd {
            EventPayload::CommandOutputDelta(p) => {
                assert_eq!(p.delta, "ok\n");
                assert!(p.is_replace());
            }
            other => panic!("unexpected payload: {other:?}"),
        }

        let conn = EventPayload::from_kind_and_value(
            AgentEventKind::ProviderConnectionUpdated,
            &json!({
                "scope": "transport",
                "state": "reconnecting",
                "message": "retrying",
                "attempt": 2,
                "maxRetries": 5,
            }),
        );
        match conn {
            EventPayload::ProviderConnectionUpdated(p) => {
                assert!(p.is_transport_scope());
                assert_eq!(p.state.as_deref(), Some("reconnecting"));
                assert_eq!(p.effective_max_attempts(), Some(&json!(5)));
            }
            other => panic!("unexpected payload: {other:?}"),
        }

        let adapter_event = NormalizedAdapterEvent::new(
            Some("native-1".into()),
            Some("turn-1".into()),
            None,
            EventPayload::TurnStarted(TurnStartedPayload {
                prompt: "Hi".into(),
                status: Some("running".into()),
                restored: true,
                ..Default::default()
            }),
        );
        let wire = adapter_event.to_value();
        let decoded = NormalizedAdapterEvent::from_value(&wire).unwrap();
        assert_eq!(decoded.kind, AgentEventKind::TurnStarted);
        assert_eq!(decoded.turn_id.as_deref(), Some("turn-1"));
        assert!(matches!(
            decoded.payload,
            EventPayload::TurnStarted(ref p) if p.prompt == "Hi" && p.restored
        ));
    }
}
