pub mod adapter_commands;
pub mod agent_file_change_blocks;
pub mod agent_file_change_evidence;
pub mod agent_history_read_result;
pub mod agent_operation_error;
pub mod agent_runtime_manifest;
pub mod agent_runtime_port;
pub mod agent_runtime_registry;
pub mod agent_runtime_resolution;
pub mod agent_session_history_port;
pub mod history_source_scope;
pub mod native_persistence_reporter;
pub mod provider_bundle;
pub mod runtime_discovery_supervisor;
pub mod sender;
pub mod tasks;

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod tests;

    #[path = "tests/history_discovery.rs"]
    mod history_discovery_tests;
}
