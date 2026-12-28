//! Local workspace path normalization for this computer's chats.
//!
//! Shared chat presentation domain lives in `features/chat_session/domain/`.
pub mod agent_workspace_path;
#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/unit/po_client/server_access/agent/local/domain/tests.rs"]
mod unit_tests;
