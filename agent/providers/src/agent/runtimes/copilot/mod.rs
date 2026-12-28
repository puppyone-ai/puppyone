//! GitHub Copilot CLI (`copilot --acp`) over the shared ACP runtime core.
//!
//! Runs locally on any computer's PuppyOne Server (including Cloud Computers,
//! where the Server installs the pinned CLI from `catalog.json` and keeps its
//! sign-in in `~/.copilot`).
pub mod bundle;
pub mod copilot_acp_adapter;
pub mod spec;
