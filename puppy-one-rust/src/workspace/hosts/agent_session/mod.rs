//! Remote Host Channel 1 (`puppyone-agent-session`) over `russh`.
//!
//! Multiplexes structured Agent session control, multimodal turn submission,
//! idempotent receipts, and cursor-resumable event streams over the exact same
//! Ed25519-certificate-authenticated SSH connection as Channel 2
//! (`puppyone-files`), reusing [`crate::agent::contract::session_port`] with
//! zero duplicated DTOs.
pub mod artifact_discovery;
pub mod bridge;
pub mod client;
pub mod protocol;
pub mod server;
#[cfg(test)]
mod tests;

pub use artifact_discovery::{FileStamp, WorkspaceArtifactSnapshot, diff_turn_artifacts};
pub use bridge::{BridgeAllow, forward_ssh_channel, is_home_directory, serve_window_bridge};
pub use client::{
    LazyRemoteAgentSessionPort, RemoteAgentSessionClient, RemoteAgentSessionPort,
};
pub use protocol::AGENT_SESSION_SUBSYSTEM;
pub use server::{
    DefaultHostAgentExecutor, HostAgentExecutor, HostAgentSessionService, HostExecutionContext,
    HostExecutionMode, HostExecutionOutput, HostRunSink,
};
