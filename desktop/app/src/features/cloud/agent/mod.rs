//! The Cloud side of chats (`features/cloud/agent`): Cloud Computer chats
//! running through each computer's PuppyOne Server.
//! - [`CloudComputerChats`] (`chats.rs`): Multi-machine cloud computer chat
//!   registry producing unified [`crate::features::chat_session::UnifiedChatItem`]s
//!   backed by `CloudComputerSessionPort`.
//!
//! All session ports live in `features/session_ports`; all Chat UI lives in
//! `features/chat_session`.
mod chats;
#[cfg(test)]
#[path = "../../../../../../tests/regression/cloud/integration/po_app/cloud/agent/parity_tests.rs"]
mod integration_tests;
mod picker;

#[cfg(test)]
pub use chats::CLOUD_AGENT_LABEL;
pub use chats::{CloudComputerChats, hosted_installation};
