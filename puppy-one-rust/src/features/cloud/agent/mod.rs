//! The Cloud side of chats (`features/cloud/agent`): which hosted and
//! personal Agents a target offers, their chats and History, and the stores
//! the Cloud session ports share.
//! - [`HostedChats`] (`chats.rs`): Multi-machine Hub pool producing unified
//!   [`crate::features::chat_session::UnifiedChatItem`]s.
//! - `byo_store` / `transcript_cache`: durable local copies of Cloud sessions.
//! - `projection`: Cloud runs as the shared Agent display.
//!
//! The session ports themselves live in `features/session_ports`
//! (`cloud_hosted`, `cloud_byo`); all Chat UI lives in `features/chat_session`.
pub(crate) mod byo_store;
mod chats;
mod history;
#[cfg(test)]
#[path = "parity_tests.rs"]
mod integration_tests;
mod picker;
mod projection;
pub(crate) mod transcript_cache;

pub use byo_store::{
    ByoSessionRecord, ByoSessionSummary, is_byo_retained, is_byo_session_id,
};
pub use chats::{HostedChats, hosted_installation};
pub use history::HostedHistory;
#[cfg(test)]
#[allow(unused_imports)]
pub use projection::project_cloud_agent_runs;
#[allow(unused_imports)]
pub use projection::project_cloud_agent_runs_with_context;
