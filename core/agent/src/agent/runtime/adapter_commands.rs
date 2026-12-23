//! The typed commands the engine gives an Agent runtime adapter: open or
//! resume a native session, start / steer / interrupt a turn, and answer an
//! approval or a question. Each has exactly the JSON shape adapters read
//! (golden tests pin it), so an adapter can still parse its native protocol
//! from [`AdapterCommand::to_value`].
//!
//! And what an adapter answers: its inspection ([`AdapterInspection`]) and
//! the native session it opened or reopened ([`ProviderSessionRecord`]).
//! Adapters still build them as JSON and read them in with
//! [`AdapterCommand::from_value`]; keys a runtime adds of its own are kept.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// A command's JSON form.
pub trait AdapterCommand: Serialize + DeserializeOwned {
    fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    fn from_value(value: &Value) -> AgentResult<Self> {
        Self::deserialize(value).map_err(|error| AgentError::new(error.to_string()))
    }
}

/// The model, effort and mode a native session opens with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSelection {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}
impl AdapterCommand for SessionSelection {}

/// Reopen the native session `thread_id` with `selection`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResume {
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(flatten)]
    pub selection: SessionSelection,
}
impl AdapterCommand for SessionResume {}

/// Start a turn. References are the contract's checked reference values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStart {
    pub prompt: String,
    /// Private invocation hint for an adapter that owns a native computer tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<crate::agent::contract::session_port::ComputerReferences>,
    /// The user message this turn records; absent lets the runtime mint
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_user_message_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub references: Vec<Value>,
    #[serde(default)]
    pub attachments: Vec<Value>,
    #[serde(default)]
    pub context_references: Vec<Value>,
}
impl AdapterCommand for TurnStart {}

/// The turn a start opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStarted {
    #[serde(default)]
    pub turn_id: String,
    /// The user message the native turn records, when the runtime echoes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_user_message_id: Option<String>,
}
impl AdapterCommand for TurnStarted {}

/// Add a message to the running turn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnSteer {
    pub turn_id: String,
    pub message: String,
    #[serde(default)]
    pub references: Vec<Value>,
}
impl AdapterCommand for TurnSteer {}

/// Stop the running turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnInterrupt {
    pub turn_id: String,
}
impl AdapterCommand for TurnInterrupt {}

/// Answer a pending approval (`accept`, `acceptForSession`, `decline`,
/// `cancel`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalResolution {
    pub request_id: String,
    pub decision: String,
    #[serde(default)]
    pub thread_id: Option<String>,
    pub turn_id: String,
}
impl AdapterCommand for ApprovalResolution {}

/// Answer a pending question, or reject it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionResolution {
    pub request_id: String,
    #[serde(default)]
    pub answers: Vec<Vec<String>>,
    #[serde(default)]
    pub rejected: bool,
    pub turn_id: String,
}
impl AdapterCommand for QuestionResolution {}

/// A key that is present, `null` included (`null` reads as `Some(Null)`; a
/// missing key is `None`).
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// A text field; any other value reads as absent, as the engine always read
/// these fields (`as_str`).
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(text) => Some(text),
        _ => None,
    })
}

/// What a runtime reports when inspected (`adapter.inspect()`). The values
/// are the contract's records, checked by `assert_agent_inspection` before
/// the engine uses them. A `null` list reads as an absent one, as the
/// contract reads them; `null` runtime, readiness, account and
/// capabilities stay `null`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInspection {
    /// The runtime's own descriptor, when it reports one.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub runtime: Option<Value>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Value>,
    /// The signed-in account, or `null` when there is none.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub account: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<Value>>,
    /// The capability snapshot (`normalize_capability_snapshot` reads it).
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<String>>,
    /// Keys this runtime adds of its own, kept as given.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
impl AdapterCommand for AdapterInspection {
    /// Anything but a record fails with the contract's own message.
    fn from_value(value: &Value) -> AgentResult<Self> {
        if !value.is_object() {
            crate::agent::contract::runtime_schema::assert_agent_inspection(value)?;
        }
        Self::deserialize(value).map_err(|error| AgentError::new(error.to_string()))
    }
}

/// The native session an adapter opened or reopened
/// (`create_session` / `resume_session` / a bootstrap's `providerSession`).
/// A `null` or non-text field reads as an absent one, as the engine reads
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSessionRecord {
    /// The native conversation's id.
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub provider_session_id: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// The Built-in Agent's model binding this session opened with.
    #[serde(default, deserialize_with = "text", skip_serializing_if = "Option::is_none")]
    pub model_binding_revision: Option<String>,
    /// Keys this runtime adds of its own, kept as given.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
impl AdapterCommand for ProviderSessionRecord {
    /// A runtime that reports no session record (`null`) opened one without
    /// details; the engine reads it as empty.
    fn from_value(value: &Value) -> AgentResult<Self> {
        if value.is_null() {
            return Ok(Self::default());
        }
        Self::deserialize(value).map_err(|error| AgentError::new(error.to_string()))
    }
}

/// A command from its JSON form, for tests that script adapters in JSON.
#[cfg(any(test, feature = "test-support"))]
pub fn command<T: AdapterCommand>(value: Value) -> T {
    T::from_value(&value).expect("a well-formed adapter command")
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_agent/runtime/adapter_commands_tests.rs"]
mod unit_tests;
