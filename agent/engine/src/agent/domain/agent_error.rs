//! [`AgentError`] lives in the contract (`po_contracts::agent::agent_error`)
//! so clients read it without the engine; the engine converts its own
//! failure types into it here.
pub use po_contracts::agent::agent_error::*;

impl From<crate::agent::domain::agent_session_actor::ActorError> for AgentError {
    fn from(error: crate::agent::domain::agent_session_actor::ActorError) -> Self {
        Self::new(error.0)
    }
}

impl From<crate::agent::domain::agent_reference_error::AgentReferenceError> for AgentError {
    fn from(error: crate::agent::domain::agent_reference_error::AgentReferenceError) -> Self {
        Self::coded(error.code, error.message).with_name("AgentReferenceError")
    }
}
