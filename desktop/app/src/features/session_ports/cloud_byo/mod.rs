//! A personal cloud computer running the user's own CLI Agent (Codex, Claude
//! Code, OpenCode, Pi) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod store;

#[cfg(test)]
pub(crate) use port::apply_byo_stream_update;
#[allow(unused_imports)]
pub use port::{ByoExecContext, CloudByoSessionPort};
#[allow(unused_imports)]
pub use store::{
    BYO_SESSION_PREFIX, ByoSessionRecord, ByoSessionSummary, clear_memory, is_byo_retained,
    is_byo_session_id, list, load, merge_remote_summaries, remove, remove_storage, save,
    summary_for,
};
