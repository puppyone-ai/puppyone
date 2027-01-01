//! Wire formats and the plain types every layer shares: UTF-16 text, the
//! clock, wake channels, geometry, file formats and kinds, the tree model, the
//! UI asset catalog, the Workspace provider contract and the Agent contract.
pub mod acp_agents;
pub mod apps;
pub mod asset_catalog;
pub mod attached_devices;
pub mod clock;
pub mod cloud;
pub mod computer;
pub mod file_kind;
pub mod formats;
pub mod geometry;
pub mod model;
pub mod server;
pub mod text;
pub mod ui_preferences;
pub mod wake;
/// `crate::workspace::contracts` (`src/workspace/contracts.rs`).
pub mod workspace {
    pub mod contracts;
}
/// `crate::agent::contract` (`src/agent/contract`).
pub mod agent {
    pub mod agent_error;
    pub mod contract;
}
