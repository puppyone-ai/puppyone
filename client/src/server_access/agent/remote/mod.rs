//! Another computer over SSH behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//!
//! `po_transport::agent_session` carries Channel 1 on SSH and local sockets.
//! These ports adapt it to chat, opening a connection on demand.
mod lazy;
mod port;

pub use lazy::{LazyRemoteAgentSessionPort, RemoteSelection};
pub use port::RemoteAgentSessionPort;
