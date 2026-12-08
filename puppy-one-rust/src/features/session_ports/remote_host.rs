//! Another computer over SSH behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//!
//! The SSH client and the host-side service live with the rest of the SSH
//! link in `workspace/hosts/agent_session` (crate `po-workspace`, which the
//! app's features sit above); this module is where chats reach it.
//! [`LazyRemoteAgentSessionPort`] connects on first use through the shared
//! host pool, so a chat opens before the other computer answers.
#[allow(unused_imports)]
pub use crate::workspace::hosts::agent_session::{
    LazyRemoteAgentSessionPort, RemoteAgentSessionPort,
};
