//! Cloud request contracts are shared by all client platforms.
//! Native sign-in and the mounted filesystem use platform-specific adapters.
pub mod workspace_agents;

pub(crate) const OPERATIONS: &str = include_str!("operations.json");
pub mod billing;
pub mod cache;
pub mod catalog;
pub mod chat_apps;
pub mod computers;
pub mod graph;
pub mod history;
pub mod livery;
pub mod locator;
pub mod organizations;
pub mod presence;
pub mod pricing;
pub mod projects;
pub mod services;

#[cfg(not(target_arch = "wasm32"))]
pub mod account;
#[cfg(not(target_arch = "wasm32"))]
pub mod authorization;
#[cfg(not(target_arch = "wasm32"))]
pub mod chat_metadata;
pub mod devices;
#[cfg(not(target_arch = "wasm32"))]
pub mod failure;
#[cfg(not(target_arch = "wasm32"))]
pub mod gateway;
#[cfg(not(target_arch = "wasm32"))]
pub mod open_link;
#[cfg(not(target_arch = "wasm32"))]
pub mod publish;
#[cfg(not(target_arch = "wasm32"))]
pub mod recovery;
#[cfg(not(target_arch = "wasm32"))]
pub mod repository;
#[cfg(not(target_arch = "wasm32"))]
pub mod workbench;
#[cfg(not(target_arch = "wasm32"))]
pub use po_transport::model_connections;
#[cfg(not(target_arch = "wasm32"))]
use workbench::model;
#[cfg(not(target_arch = "wasm32"))]
pub use workbench::{Prepared, Target, opening, prepare_running, storage_identity};
