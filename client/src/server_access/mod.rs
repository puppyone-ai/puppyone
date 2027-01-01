//! Connect a client to an authorized computer over IPC or a Cloud relay.
pub use po_contracts::server::{ServerError, access, protocol};
pub mod session;

pub(crate) const OPERATIONS: &str = include_str!("operations.json");
#[cfg(not(target_arch = "wasm32"))]
pub mod apps;
#[cfg(not(target_arch = "wasm32"))]
pub use po_transport::{agent_session, identity, profile::AVAILABLE};
// Only protocol tests need an untyped peer. Product callers use local::LocalServer.
#[cfg(all(not(target_arch = "wasm32"), any(test, feature = "test-support")))]
pub use po_transport::control;
#[cfg(all(not(target_arch = "wasm32"), not(any(test, feature = "test-support"))))]
pub(crate) use po_transport::control;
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
pub use po_transport::lines::Allow as CapabilityCheck;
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
