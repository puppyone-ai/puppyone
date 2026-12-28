//! `electron/main/agent/runtimes/workbuddy`.
pub mod bundle;
pub mod installation;
pub mod setup;
pub mod spec;
#[cfg(test)]
mod tests;
pub mod workbuddy_acp_adapter;
pub mod workbuddy_channels;
pub mod workbuddy_completion_inspector;
pub mod workbuddy_config_directory;
pub mod workbuddy_discovery;
pub mod workbuddy_environment;
pub mod workbuddy_history_source;
pub mod workbuddy_identity;
pub mod workbuddy_runtime_definition;
