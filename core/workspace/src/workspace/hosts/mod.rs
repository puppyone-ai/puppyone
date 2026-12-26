//! Connect a client to an authorized computer over IPC or a Cloud relay.
pub use po_transport::{access, agent_session, control, identity, profile::AVAILABLE, protocol};
pub mod clients;
pub mod computer;
pub mod device;
pub mod lines;
pub mod remote;
pub mod ssh;
pub mod status_client;
#[cfg(test)]
pub use po_server_runtime::testing;
#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../../../tests/regression/hosts/live/po_workspace/hosts/acceptance.rs"]
pub(crate) mod e2e_live_tests;
