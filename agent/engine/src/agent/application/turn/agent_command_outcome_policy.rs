//! `application/turn/agent-command-outcome-policy.mjs`: native request
//! failures are either authoritative rejections or ambiguous delivery
//! failures. Only the native boundary may mark delivery as unknown;
//! message-text guessing would make protocol and mock behavior diverge.
use crate::agent::domain::agent_error::{AgentError, AgentErrorCode, DeliveryOutcome};

/// `isAgentDeliveryOutcomeUnknown(error)`.
pub fn is_agent_delivery_outcome_unknown(error: &AgentError) -> bool {
    error.is_delivery_unknown()
}

/// `agentDeliveryOutcomeUnknownError(message)`.
pub fn agent_delivery_outcome_unknown_error(message: &str) -> AgentError {
    AgentError::with_typed_code(AgentErrorCode::AgentDeliveryUnknown, message)
        .with_name("AgentDeliveryOutcomeUnknownError")
        .with_delivery_outcome(DeliveryOutcome::Unknown)
}
