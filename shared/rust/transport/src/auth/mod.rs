//! Native account authority. No GPUI, browser SDK, or workspace save queue.
mod callback;
pub mod deployment;
mod http;
pub mod model;
pub mod reservation;
mod result_page;
mod routes;
pub use routes::Routes;
pub mod reasons;
mod service;
mod store;
mod transport;
#[cfg(any(test, feature = "test-support"))]
pub use http::connect_test_exec_websocket;
pub use http::get_json;
pub use model::{Entry, Environment, Error, Snapshot, Status};
pub use service::{Broker, BrowserEvent};
#[cfg(feature = "test-support")]
pub mod e2e_harness;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
mod fixtures;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub use fixtures::{
    Responder, ScreenResponder, SignInControl, account_fixture, protocol_fixture,
    refresh_token_broker, relogin, responding_account_fixture, responding_live_account_fixture,
    responding_live_account_with_connection, responding_screen_account_fixture, sign_in_again,
    sign_in_fixture,
};
/// A refused managed inference read as the product reads one (its
/// reviewed `ai_*` code and request id survive, never the service's prose):
/// for a PuppyOne Server, which streams with its own model token.
pub fn completion_refusal(
    status: u16,
    value: &serde_json::Value,
    request_id: Option<&str>,
) -> Error {
    transport::completion_error(status, value, request_id)
}
pub use transport::{
    BILLING_DISABLED, Cancellation, ServerTunnel, PROJECT_LIMIT_EXCEEDED, ScreenReceiver,
    ScreenSender, ScreenSocket, ServiceCode, StreamEvent,
};

/// "Return to PuppyOne Desktop" on the sign-in result page: the app comes
/// forward (`onReturnToApp`). The UI listens once, for the whole process.
fn reveal() -> &'static (async_channel::Sender<()>, async_channel::Receiver<()>) {
    static REVEAL: std::sync::OnceLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
        std::sync::OnceLock::new();
    REVEAL.get_or_init(async_channel::unbounded)
}
pub(crate) fn reveal_app() {
    let _ = reveal().0.try_send(());
}
pub fn reveal_requests() -> async_channel::Receiver<()> {
    reveal().1.clone()
}

/// Localized user-facing message for a sign-in error (#121), shared by
/// desktop and the phone apps: never raw English fallback strings in another
/// locale, and OS-specific next steps when system credential storage is blocked.
pub fn error_message(error: Error, status: Option<Status>, os: crate::platform::os::Os) -> &'static str {
    use crate::platform::os::Os;
    let key = match error {
        Error::SecureStorage if status == Some(Status::StorageBlocked) => "native.auth.error.secureStorageSignOut",
        Error::SecureStorageLocked => "native.credentials.locked",
        Error::SecureStorage | Error::Unsupported => match os {
            Os::Macos => "native.auth.error.secureStorageMac",
            Os::Windows => "native.auth.error.secureStorageWindows",
            Os::Linux => "native.auth.error.secureStorageLinux",
            Os::Other => "native.auth.error.secureStorageGeneric",
        },
        Error::Configuration => "native.auth.error.configuration",
        Error::Unavailable => "native.auth.error.unavailable",
        Error::Timeout => "native.auth.error.timeout",
        Error::InvalidResponse => "native.auth.error.invalidResponse",
        Error::InvalidCredentials => "native.auth.error.invalidCredentials",
        Error::SessionChanged => "native.auth.error.sessionChanged",
        Error::Cancelled => "native.auth.error.cancelled",
        Error::Expired => "native.auth.error.expired",
        Error::NoProviders => "native.auth.error.noProviders",
        Error::RemoteLogoutUnavailable => "native.auth.error.remoteLogoutUnavailable",
        Error::Http(_) | Error::Service(_, _) | Error::Response(..) => "native.auth.error.requestFailed",
        Error::OutcomeUnknown => "native.auth.error.outcomeUnknown",
    };
    crate::localization::t(key)
}

#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../tests/regression/cloud/integration/po_transport/auth/http_tests.rs"]
    mod http_tests;
    #[path = "../../../../../tests/regression/cloud/integration/po_transport/auth/tests.rs"]
    mod tests;
}
