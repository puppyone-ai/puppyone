//! `infrastructure/electron`: the window's Agent client over the host
//! thread (the preload bridge and `electronAgentClient.ts`).
pub mod agent_host_client;
pub mod agent_host_global;
pub mod project_agent_client;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
pub mod window_runtime;
#[cfg(test)]
pub mod test_host;
