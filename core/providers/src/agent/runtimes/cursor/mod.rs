//! `electron/main/agent/runtimes/cursor`.
pub mod bundle;
pub mod cursor_acp_adapter;
pub mod cursor_completion_inspector;
pub mod cursor_discovery;
pub mod cursor_history_source;
pub mod cursor_identity;
pub mod cursor_local_probe;
pub mod cursor_runtime_definition;
pub mod cursor_tool;
pub mod hooks;
pub mod installation;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/cursor/tests.rs"]
mod integration_tests;
pub mod setup;
pub mod spec;
