//! Canonical Agent event envelope, exhaustive event kind enum, and typed usage
//! metrics shared across `po-contracts`, `po-agent`, and presentation layers.
use super::super::js;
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

/// Typed canonical Agent event envelope committed by the Agent session actor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    #[serde(default = "default_event_version")]
    pub version: u32,
    pub sequence: i64,
    #[serde(default)]
    pub emitted_at: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default)]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: AgentEventKind,
    #[serde(default = "empty_payload")]
    pub payload: Value,
}

fn default_event_version() -> u32 {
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

    /// Decodes usage metrics when this event carries `usage.updated`.
    pub fn usage(&self) -> Option<UsageMetrics> {
        (self.kind == AgentEventKind::UsageUpdated).then(|| UsageMetrics::from_payload(&self.payload))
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
mod tests {
    use super::*;
    use crate::agent::contract::constants::AGENT_EVENT_TYPES;
    use serde_json::json;

    #[test]
    fn event_kind_matches_every_canonical_agent_event_type() {
        for &raw in AGENT_EVENT_TYPES {
            let kind = AgentEventKind::parse(raw)
                .unwrap_or_else(|| panic!("missing AgentEventKind variant for {raw}"));
            assert_eq!(kind.as_str(), raw);
            let serialized = serde_json::to_value(kind).unwrap();
            assert_eq!(serialized, Value::from(raw));
            let parsed: AgentEventKind = serde_json::from_value(serialized).unwrap();
            assert_eq!(parsed, kind);
        }
        assert!(AgentEventKind::parse("unknown.event").is_none());
    }

    #[test]
    fn agent_event_round_trips_and_implements_event_view() {
        let raw = json!({
            "version": 1,
            "sequence": 7,
            "emittedAt": "2026-12-02T00:00:00.000Z",
            "sessionId": "session-1",
            "runtimeId": "claude",
            "providerSessionId": "native-1",
            "turnId": "turn-1",
            "itemId": "item-1",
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
        assert_eq!(event.to_value(), raw);

        let unknown = json!({
            "version": 1,
            "sequence": 8,
            "type": "not.a.real.event",
            "payload": {},
        });
        assert!(AgentEvent::from_value(&unknown).is_err());
    }
}
