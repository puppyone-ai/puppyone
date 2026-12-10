//! Another computer over SSH behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//!
//! The SSH channel and its wire client (`RemoteAgentSessionClient`) live with
//! the rest of the SSH link in `workspace/hosts/agent_session`, as the Cloud's
//! HTTP client lives in `workspace/cloud`; this module is the chat's adapter
//! over it: the port, and its lazily connecting form that names the computer
//! when PuppyOne is not open there.
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod lazy;
mod port;

pub use lazy::LazyRemoteAgentSessionPort;
pub use port::RemoteAgentSessionPort;
