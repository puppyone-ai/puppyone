//! Account sign-in flow and authenticated Cloud authority.
pub use po_transport::auth::*;

mod login;
pub use login::LoginScope;

#[cfg(test)]
mod main_flow;

#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../../tests/regression/cloud/live/po_client/cloud_access/account/live_e2e.rs"]
mod e2e_live_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/cloud_access/account/routes.rs"]
mod integration_tests;
