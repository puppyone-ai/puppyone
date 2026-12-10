//! The Agent engine: domain, application, protocols shared by several
//! products, transports, persistence, the in-process host the window talks
//! to and the local Host server. It names no Agent product: the products
//! live in `po-providers` and are installed into its registries
//! (`agent::host::provider_registry::install_builtin_providers`) by every
//! composition root; with none installed the engine refuses to start.
pub mod agent;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::{clock, text};
pub(crate) use po_platform::{platform, rusqlite};
pub(crate) use po_workspace::cloud;
