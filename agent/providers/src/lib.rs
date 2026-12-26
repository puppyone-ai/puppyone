//! The Agent products on top of the Agent engine.
//!
//! Every product keeps its Provider (runtime, adapter, installation, setup,
//! history source) in `agent/runtimes/<product>/`; the engine (`po-agent`)
//! names none of them. [`install`] registers the products with the engine's
//! registries, and [`start_production_server`] composes the engine with them.
//!
//! `agent` is the engine's module tree with the products and the Built-in
//! Agent's model connections added, so product code names engine modules
//! the way it always has (`crate::agent::runtime::…`).
pub mod agent {
    pub use po_agent::agent::*;
    /// The Built-in Agent's model connections: their configuration and
    /// credentials (`electron/main/model-connections`).
    pub mod model_connections;
    pub mod runtimes;
}

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::{clock, text};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_workspace::{cloud, workspace};

pub use agent::runtimes::catalog::{builtin_bundles, install};
pub use agent::host::agent_host::{AgentHostHandle, RecordsLocation};
pub use agent::runtimes::production_host::{AgentHostOptions, start_production_server};
pub use agent::runtimes::puppyone_agent::native_kernel::{
    GitPublisher, set_git_publisher, set_git_publisher_for_data_dir,
};

/// A test binary that links the products installs them before any test
/// runs, the way every composition root does first thing (`main`, the Host
/// process). Without it a test that reads a product list would pass or fail
/// depending on whether another test happened to install them first.
#[cfg(any(test, feature = "test-support"))]
#[ctor::ctor(unsafe)]
fn install_for_tests() {
    install();
}
