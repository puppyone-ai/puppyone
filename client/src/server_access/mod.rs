//! Connect a client to an authorized computer over IPC or a Cloud relay.
pub use po_contracts::server::{access, protocol};
pub mod session;

pub(crate) const OPERATIONS: &str = include_str!("operations.json");
#[cfg(not(target_arch = "wasm32"))]
pub use po_transport::{agent_session, control, identity, profile::AVAILABLE};
#[cfg(not(target_arch = "wasm32"))]
pub mod agent;
#[cfg(not(target_arch = "wasm32"))]
pub mod connections;
#[cfg(not(target_arch = "wasm32"))]
pub mod execute;
#[cfg(not(target_arch = "wasm32"))]
pub mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod git;
#[cfg(not(target_arch = "wasm32"))]
pub mod lines;
#[cfg(not(target_arch = "wasm32"))]
pub mod local;
#[cfg(not(target_arch = "wasm32"))]
pub mod screen;
#[cfg(not(target_arch = "wasm32"))]
pub mod ssh;
#[cfg(not(target_arch = "wasm32"))]
pub mod terminal;
#[cfg(test)]
pub use po_server_runtime::testing;
#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../tests/regression/computers/live/po_client/server_access/acceptance.rs"]
pub(crate) mod e2e_live_tests;
