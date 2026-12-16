//! Session ports: every way a chat reaches a machine, behind the one
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort)
//! interface.
//!
//! All real computers — this computer (`channel1.sock`), another computer over
//! SSH, and a cloud computer — share the unified Channel 1 [`HostClient`] in
//! `po-client`. Desktop keeps only the test/dev-capture in-process Channel 1
//! global (`agent_host_global`).
mod catalog;
pub(crate) use catalog::{CatalogStart, follow_catalog};

#[cfg(any(test, feature = "dev-capture"))]
#[path = "local/infrastructure/host/agent_host_global.rs"]
mod agent_host_global;
#[allow(unused_imports)]
pub use po_client::features::session_ports::cloud_computer;
use po_client::features::session_ports::{local, memory, remote_host};

#[cfg(test)]
#[allow(unused_imports)]
pub use agent_host_global::install_for_test;
#[cfg(any(test, feature = "dev-capture"))]
#[allow(unused_imports)]
pub use agent_host_global::in_process_channel1_service;
#[allow(unused_imports)]
pub use po_client::features::session_ports::host::{
    CatalogUpdates, HostClient, HostHistorySource, inspection_from_capabilities,
};
#[allow(unused_imports)]
pub use local::resolve_agent_workspace_provider_path;
#[cfg(any(test, feature = "dev-capture"))]
#[allow(unused_imports)]
pub use local::create_agent_error;
#[cfg(test)]
#[allow(unused_imports)]
pub use local::{JsonEdit, edit_projection, typed};
#[allow(unused_imports)]
pub use memory::{
    MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
};
#[allow(unused_imports)]
pub use remote_host::{LazyRemoteAgentSessionPort, RemoteAgentSessionPort};
