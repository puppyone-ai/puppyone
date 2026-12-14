//! Pure-contract JSON fixture helpers for unit tests and visual captures
//! (`typed`, `JsonEdit`, `edit_projection`, `create_agent_error`). Zero engine
//! dependencies.
use crate::agent::contract::dto::ErrorParams;
use crate::agent::contract::session_port::ErrorDescriptor;
#[cfg(any(test, feature = "test-support"))]
use serde_json::Value;

/// Builds a contract [`ErrorDescriptor`] from a known error code and optional
/// formatting parameters.
pub fn create_agent_error(code: &str, params: Option<ErrorParams>) -> ErrorDescriptor {
    ErrorDescriptor {
        code: code.to_owned(),
        params: params.unwrap_or_default(),
        ..ErrorDescriptor::default()
    }
}

/// Tests: a contract value edited in its transport form, written back when
/// the edit ends (`state.inspection.capabilities.x = …` in the product's
/// suites).
#[cfg(any(test, feature = "test-support"))]
pub struct JsonEdit<'a, T: serde::Serialize + serde::de::DeserializeOwned> {
    target: &'a mut T,
    json: Value,
}

#[cfg(any(test, feature = "test-support"))]
impl<'a, T: serde::Serialize + serde::de::DeserializeOwned> JsonEdit<'a, T> {
    pub fn new(target: &'a mut T) -> Self {
        let json = serde_json::to_value(&*target).expect("serializable");
        Self { target, json }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl<T: serde::Serialize + serde::de::DeserializeOwned> std::ops::Deref for JsonEdit<'_, T> {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.json
    }
}

#[cfg(any(test, feature = "test-support"))]
impl<T: serde::Serialize + serde::de::DeserializeOwned> std::ops::DerefMut for JsonEdit<'_, T> {
    fn deref_mut(&mut self) -> &mut Value {
        &mut self.json
    }
}

#[cfg(any(test, feature = "test-support"))]
impl<T: serde::Serialize + serde::de::DeserializeOwned> Drop for JsonEdit<'_, T> {
    fn drop(&mut self) {
        *self.target =
            serde_json::from_value(std::mem::take(&mut self.json)).expect("a well-formed edit");
    }
}

/// Tests: the typed display of a display in transport form.
#[cfg(any(test, feature = "test-support"))]
pub fn projection_of(display: &Value) -> crate::agent::contract::dto::AgentProjection {
    let display = crate::agent::contract::display_types::AgentDisplay::from_value(display)
        .expect("a well-formed display");
    crate::agent::contract::dto::AgentProjection::project(&display, None).expect("a typed display")
}

/// Tests: a projection in transport form.
#[cfg(any(test, feature = "test-support"))]
pub fn projection_json(projection: &crate::agent::contract::dto::AgentProjection) -> Value {
    serde_json::from_str(&projection.to_json_string()).expect("display JSON")
}

/// Tests: edits a projection in its transport form.
#[cfg(any(test, feature = "test-support"))]
pub fn edit_projection(
    projection: &mut crate::agent::contract::dto::AgentProjection,
    edit: impl FnOnce(&mut Value),
) {
    let mut display = projection_json(projection);
    edit(&mut display);
    *projection = projection_of(&display);
}

/// Tests: a contract type from its transport form.
#[cfg(any(test, feature = "test-support"))]
pub fn typed<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("a well-formed fixture")
}
