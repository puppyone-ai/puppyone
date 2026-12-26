//! Remote Server Channel 1 (`puppyone-agent-session`) over `russh`.
//!
//! Multiplexes structured Agent session control, multimodal turn submission,
//! idempotent receipts, and cursor-resumable event streams over the exact same
//! Ed25519-certificate-authenticated SSH connection as Channel 2
//! (`puppyone-files`), reusing [`crate::agent::contract::session_port`] with
//! zero duplicated DTOs.
pub mod bridge;
pub mod client;
/// Channel 1 golden contract shared with the Cloud's Python client.
#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_transport/agent_session/contract.rs"]
mod contract;
pub mod local_socket;
pub use po_contracts::server::agent_session as protocol;
pub mod server;
pub use bridge::{BridgeAllow, forward_ssh_channel, is_home_directory, serve_window_bridge};
pub use client::{AgentSessionClient, EventSubscription, RemoteAgentSessionClient};
pub use local_socket::{
    LOCAL_CHANNEL1_SOCKET, LOCAL_CHANNEL1_TOKEN, LocalChannel1Server, LocalWelcome,
    connect_local_socket, connect_local_socket_with_welcome, paths as local_socket_paths,
    probe_local_socket_version,
};
pub use protocol::{
    AGENT_SESSION_PROTOCOL_VERSION, AGENT_SESSION_SUBSYSTEM, AGENT_SESSION_V1_OPS,
    AGENT_SESSION_V2_OPS,
};
pub use server::Channel1Handler;
