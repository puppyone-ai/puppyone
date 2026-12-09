//! The typed commands the engine gives an Agent runtime adapter: open or
//! resume a native session, start / steer / interrupt a turn, and answer an
//! approval or a question. Each has exactly the JSON shape adapters read
//! (golden tests pin it), so an adapter can still parse its native protocol
//! from [`AdapterCommand::to_value`].
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// A command from its JSON form, for tests that script adapters in JSON.
#[cfg(any(test, feature = "test-support"))]
pub fn command<T: AdapterCommand>(value: Value) -> T {
    T::from_value(&value).expect("a well-formed adapter command")
}

#[cfg(test)]
#[path = "adapter_commands_tests.rs"]
mod unit_tests;
