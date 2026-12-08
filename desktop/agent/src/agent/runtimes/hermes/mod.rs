//! `electron/main/agent/runtimes/hermes`.
pub mod hermes_acp_adapter;
pub mod hermes_discovery;
pub mod hermes_history_source;
pub mod hermes_identity;
pub mod hermes_runtime_definition;
#[cfg(test)]
#[path = "tests.rs"]
mod unit_tests;
