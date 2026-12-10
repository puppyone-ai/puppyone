pub mod acp_registry;
pub mod catalog;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "live-tests"))]
#[path = "live_tests.rs"]
mod e2e_live_tests;
pub mod hermes;
pub mod opencode_native;
pub mod opencode_protocol;
pub mod pi;
pub mod production_host;
pub mod puppyone_agent;
pub mod remote_byo_runner;
pub mod workbuddy;

#[cfg(all(test, unix))]
#[path = "discovery_tests.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod display_acceptance_tests;
    mod file_change_tests;
}
