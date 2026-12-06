//! The hosted Agent (`features/cloud/agent`): its controller and Hub, the
//! projection of its runs, its History, and its conversation, which
//! composes the Agent window's shared chat views.
mod attachments;
pub(crate) mod byo_store;
mod chats;
mod controller;
mod conversation;
mod history;
mod item;
mod projection;
mod session_port_adapter;
mod transcript_cache;

pub use byo_store::{
    ByoSessionRecord, ByoSessionSummary, is_byo_retained, is_byo_session_id,
};
pub use chats::{HostedChats, hosted_installation};
pub use controller::*;
#[cfg(test)]
pub use conversation::CloudAgentConversation;
pub use history::HostedHistory;
pub use item::CloudAgentItem;
#[cfg(test)]
pub use projection::project_cloud_agent_runs;
pub use projection::project_cloud_agent_runs_with_context;
#[allow(unused_imports)]
pub use session_port_adapter::CloudAgentSessionPort;
