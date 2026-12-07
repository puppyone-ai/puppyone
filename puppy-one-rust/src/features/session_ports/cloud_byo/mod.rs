//! A personal cloud computer running the user's own CLI Agent (Codex, Claude
//! Code, OpenCode, Pi) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
mod port;

#[allow(unused_imports)]
pub use port::{ByoExecContext, CloudByoSessionPort};
#[cfg(test)]
pub(crate) use port::apply_byo_stream_update;
