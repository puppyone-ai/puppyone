//! The Cloud side of chats (`features/cloud/agent`): which hosted and
//! personal Agents a target offers, their chats and History.
//! - [`HostedChats`] (`chats.rs`): Multi-machine Hub pool producing unified
//!   [`crate::features::chat_session::UnifiedChatItem`]s.
//!
//! The session ports themselves, with the stores they keep (BYO sessions,
//! the hosted transcript cache) and the Cloud runs' display, live in
//! `features/session_ports`; all Chat UI lives in `features/chat_session`.
mod chats;
mod history;
#[cfg(test)]
#[path = "parity_tests.rs"]
mod integration_tests;
mod picker;

pub use chats::{HostedChats, hosted_installation};
pub use history::HostedHistory;
