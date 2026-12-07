//! Pure Local Host (`desktop_agent`) domain logic:
//! runtime provider routing, session-open error mapping, and local workspace
//! path normalization.
//!
//! Shared chat presentation domain lives in `features/chat_session/domain/`.
pub mod agent_provider_routing;
pub mod agent_session_open_error;
pub mod agent_workspace_path;
#[cfg(test)]
#[path = "tests.rs"]
mod unit_tests;
