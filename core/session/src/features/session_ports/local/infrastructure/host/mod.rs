//! `infrastructure/electron`: the window's Agent client over the host
//! thread (the preload bridge and `electronAgentClient.ts`).
pub mod agent_host_client;
#[cfg(unix)]
pub mod host_connection;
pub mod project_agent_client;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod test_host;
