//! Another computer over SSH behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//!
//! The SSH client and the host-side service live with the rest of the SSH
//! link in `workspace/hosts/agent_session` (the cross-machine work there is
//! still moving); this module is where chats reach it.
#[allow(unused_imports)]
pub use crate::workspace::hosts::agent_session::RemoteAgentSessionPort;
