//! `electron/main/agent/runtimes/cursor`.
pub mod cursor_acp_adapter;
pub mod cursor_completion_inspector;
pub mod cursor_discovery;
pub mod cursor_history_source;
pub mod cursor_identity;
pub mod cursor_runtime_definition;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
pub mod spec;
