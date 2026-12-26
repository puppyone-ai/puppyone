pub mod acp_registry;
pub mod catalog;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../../../tests/regression/agent/live/po_providers/runtimes/live_tests.rs"]
mod e2e_live_tests;
pub mod hermes;
pub mod opencode_native;
pub mod opencode_protocol;
pub mod pi;
pub mod production_engine;
pub mod puppyone_agent;
pub mod workbuddy;

#[cfg(all(test, unix))]
#[path = "../../../../../tests/regression/agent/integration/po_providers/runtimes/discovery_tests.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../tests/regression/agent/unit/po_providers/runtimes/display_acceptance_tests.rs"]
    mod display_acceptance_tests;
    #[path = "../../../../../tests/regression/agent/unit/po_providers/runtimes/file_change_tests.rs"]
    mod file_change_tests;
}
