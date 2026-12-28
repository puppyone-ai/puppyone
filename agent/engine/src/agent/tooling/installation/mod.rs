//! `electron/main/local-agent-installation`: which local Agent installations
//! exist and which executable each one launches. Setup and activation live
//! in `local_agent_setup`.
pub mod candidate_identity;
pub mod executable_resolver;
pub mod installation_definition;
pub mod installation_registry;
pub mod installation_service;
pub mod managed_installation_layout;
#[cfg(all(test, unix))]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../tests/regression/agent/integration/po_agent/tooling/installation/tests.rs"]
    mod tests;
}
