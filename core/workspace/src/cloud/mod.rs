//! The Cloud client below the UI: the account's sign-in broker and request
//! authority ([`auth`]) and the first publication's journal, Git transfer
//! and credentials ([`publication`]). Workspaces, the Agent and features
//! build on these; nothing here paints.
pub use po_transport::auth;
pub mod publication;

#[cfg(test)]
mod main_flow;

#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../../tests/regression/cloud/live/po_workspace/cloud/live_e2e.rs"]
mod e2e_live_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_workspace/cloud/routes.rs"]
mod integration_tests;
