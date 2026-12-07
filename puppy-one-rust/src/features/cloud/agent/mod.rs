//! Cloud Agent Channel 1 backend drivers (`features/cloud/agent`):
//! - [`CloudHostedSessionPort`] (`session_port_adapter.rs`): Dual-Plane Cloud
//!   Hosted (`cloud-pi`) driver over [`Hub`] + SWR cache + durable receipts + SSE.
//! - [`CloudByoSessionPort`] (`byo_port_adapter.rs`): Cloud Personal BYO driver
//!   over `byo_store` + `po-agent::host::remote_byo`.
//! - [`HostedChats`] (`chats.rs`): Multi-machine Hub pool producing unified
//!   [`crate::features::chat_session::UnifiedChatItem`]s.
//!
//! All Cloud Chat UI rendering lives exclusively in `features/chat_session`.
mod byo_port_adapter;
pub(crate) mod byo_store;
mod chats;
mod controller;
mod history;
#[cfg(test)]
#[path = "parity_tests.rs"]
mod integration_tests;
mod picker;
mod projection;
mod session_port_adapter;
mod transcript_cache;

#[allow(unused_imports)]
pub use byo_port_adapter::{ByoExecContext, CloudByoSessionPort};
pub use byo_store::{
    ByoSessionRecord, ByoSessionSummary, is_byo_retained, is_byo_session_id,
};
pub use chats::{HostedChats, hosted_installation};
pub use controller::{Hub, INSTALLATION_ID, LABEL, storage_dir};
pub use history::HostedHistory;
#[cfg(test)]
#[allow(unused_imports)]
pub use projection::project_cloud_agent_runs;
#[allow(unused_imports)]
pub use projection::project_cloud_agent_runs_with_context;
#[allow(unused_imports)]
pub use session_port_adapter::{CloudAgentSessionPort, CloudHostedSessionPort};
