//! `electron/main/agent/runtimes/hermes`.
pub mod bundle;
pub mod hermes_acp_adapter;
pub mod hermes_discovery;
pub mod hermes_history_source;
pub mod hermes_identity;
pub mod hermes_runtime_definition;
pub mod hooks;
pub mod installation;
pub mod setup;
pub mod spec;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/hermes/tests.rs"]
mod unit_tests;
