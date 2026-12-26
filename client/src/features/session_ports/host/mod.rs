//! Unified Channel 1 [`AgentClient`] and [`HostHistorySource`]: one client type
//! for every PuppyOne Host — this computer (local socket), another computer
//! (SSH tunnel), a cloud computer (SSH tunnel with wake), and in-process test
//! / capture hosts (duplex stream).
//!
//! Only the transport ([`Channel1Connector`]) differs; every RPC, push event
//! subscription, display projection, file-reference flow, and session-control
//! command speaks the exact same Channel 1 wire protocol.
mod catalog;
mod client;
mod history;

pub use catalog::{CatalogStart, PickerCatalog};

pub use client::{
    CatalogUpdates, Channel1Connector, DirectClientTransport, DuplexServiceTransport, HostCatalog,
    AgentClient, LocalSocketTransport, SshHostTransport, inspection_from_capabilities,
};
pub use history::HostHistorySource;
