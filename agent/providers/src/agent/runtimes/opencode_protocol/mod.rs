//! `electron/main/agent/runtimes/opencode-protocol`.
pub mod opencode_acp_adapter;
pub mod opencode_history_source;
pub mod opencode_security_policy;
pub mod opencode_version;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/opencode_protocol/tests.rs"]
mod unit_tests;
