//! This computer (`This Mac`): in production the Agent engine runs in the
//! local PuppyOne Host process (`puppyone --puppyone-host`) reached over the
//! local Channel 1 Unix socket (`channel1.sock`) via the unified
//! [`HostClient`](super::host::HostClient).
//!
//! All computers — this computer, another computer over SSH, and a cloud
//! computer — speak the exact same Channel 1 v2 protocol and share the same
//! client code. This module keeps only local workspace path normalization and
//! pure-contract JSON fixture helpers.
pub(crate) mod domain;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub(crate) mod fixtures;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;

pub use domain::agent_workspace_path::resolve_agent_workspace_provider_path;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub use fixtures::create_agent_error;
#[cfg(any(test, feature = "test-support"))]
pub use fixtures::{JsonEdit, edit_projection, typed};
