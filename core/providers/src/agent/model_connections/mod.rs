pub mod configuration;
pub mod drivers;
/// The Cloud's PuppyOne compute for a Host, in memory, for tests.
#[cfg(any(test, feature = "test-support"))]
pub mod fake_managed_cloud;
pub mod host_access;
pub mod managed;
/// The port the runtimes lease through lives in the engine.
pub use crate::agent::runtime::model_connection_port as port;
pub mod schema;
pub mod service;
pub mod snapshot;
pub mod wallet;

#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;

pub use crate::agent::runtimes::puppyone_agent::native_model_connections::catalog_revision;
pub use service::{ModelConnectionService, ServiceComputeAccount};
pub use snapshot::{
    CatalogStatus, ConnectionCatalog, ManagedComputeSnapshot, ModelConnectionSnapshot,
};

/// The account PuppyOne compute bills: the app's signed-in Cloud account
/// while Payments is on. The composition hands it to the Agent's model
/// connections; the Agent never reaches for the app's account itself.
pub trait ComputeAccount: Send + Sync {
    /// The broker and binding managed compute may use now, if any.
    fn current(
        &self,
    ) -> Option<(
        std::sync::Arc<crate::cloud::auth::Broker>,
        crate::cloud::auth::model::Binding,
    )>;

    /// Notes a reservation id returned by `/ai/chat/completions` (`x-puppyone-reservation-id`).
    fn note_reservation(
        &self,
        binding: &crate::cloud::auth::model::Binding,
        reservation_id: &str,
        model_id: &str,
    ) {
        crate::cloud::auth::reservation::note(binding, reservation_id, model_id);
    }

    /// Invoked once a managed inference stream ends so the wallet refreshes
    /// balance & usage receipts promptly.
    fn on_inference_finished(&self) {}

    /// A PuppyOne Host's own access and the binding it bills, when this
    /// account is a Host's: no person is signed in here, and the Host
    /// streams with a model token instead (ADR-025 C).
    fn host(
        &self,
    ) -> Option<(
        std::sync::Arc<host_access::HostAccess>,
        crate::cloud::auth::model::Binding,
    )> {
        None
    }
}
/// A shared [`ComputeAccount`].
pub type ComputeAccountRef = std::sync::Arc<dyn ComputeAccount>;

/// No account to bill: PuppyOne compute is not offered.
pub struct NoComputeAccount;
impl ComputeAccount for NoComputeAccount {
    fn current(
        &self,
    ) -> Option<(
        std::sync::Arc<crate::cloud::auth::Broker>,
        crate::cloud::auth::model::Binding,
    )> {
        None
    }
}
