//! Connect a client to an authorized computer over IPC or a Cloud relay.
pub use po_transport::{access, agent_session, control, identity, profile::AVAILABLE, protocol};
pub mod agent;
pub mod connections;
pub mod execute;
pub mod files;
pub mod git;
pub mod lines;
pub mod screen;
pub mod ssh;
pub mod terminal;
#[cfg(test)]
pub use po_server_runtime::testing;
#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../tests/regression/hosts/live/po_client/server_access/acceptance.rs"]
pub(crate) mod e2e_live_tests;
