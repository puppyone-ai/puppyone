//! A personal cloud computer running the user's own CLI Agent (Codex, Claude
//! Code, OpenCode, Pi) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort),
//! and everything that gets the CLI there ([`agent_compute`]).
pub mod agent_compute;
mod cli;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod store;
mod turn;

pub use cli::{
    cli_icon_key, cli_label, cloud_byo_agent_from_installation_id, cloud_byo_installation_id,
    default_cloud_byo_agent, default_cloud_byo_agents, reasoning_effort_as_str,
    reasoning_effort_from_str,
};
#[cfg(any(test, feature = "test-support"))]
pub use port::apply_byo_stream_update;
#[allow(unused_imports)]
pub use port::{ByoExecContext, CloudByoSessionPort};
#[allow(unused_imports)]
pub use store::{
    BYO_SESSION_PREFIX, ByoSessionRecord, ByoSessionSummary, clear_memory, is_byo_retained,
    is_byo_session_id, list, load, merge_remote_summaries, remove, remove_storage, restore_record,
    save, summary_for,
};
pub use turn::{ByoTurn, ByoTurnStarter, PersonalByoStreamHandle};
