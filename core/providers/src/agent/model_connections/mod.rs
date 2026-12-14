pub use po_workspace::workspace::model_connections::{
    CatalogStatus, ComputeAccount, ComputeAccountRef, ConnectionCatalog, ManagedComputeSnapshot,
    ModelConnectionSnapshot, NoComputeAccount, catalog_revision, config_generation, configuration,
    connection_catalog, drivers, managed, product_connection_id, schema, snapshot, wallet,
};
pub mod host_access;
/// The Cloud's PuppyOne compute for a Host, in memory, for tests.
#[cfg(any(test, feature = "test-support"))]
pub mod fake_managed_cloud;
/// The port the runtimes lease through lives in the engine.
pub use crate::agent::runtime::model_connection_port as port;
pub mod service;

#[cfg(test)]
#[path = "../../../../../tests/regression/model-connections/integration/po_providers/model_connections/tests.rs"]
mod integration_tests;

pub use service::{ModelConnectionService, ServiceComputeAccount};
