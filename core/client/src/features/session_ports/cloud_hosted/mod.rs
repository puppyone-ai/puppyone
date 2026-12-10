//! PuppyOne Cloud hosted Agent (`cloud-pi`) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort):
//! the target [`Hub`] (connection, Agents, history catalog), the per-tab
//! [`controller`] (durable receipts, sequence-resumed event reads, Stop and
//! approvals against the exact run), the [`port`] that exposes them, and
//! the Cloud's History ([`HostedHistory`]) over where it keeps its sessions,
//! one computer's whole chat list ([`computer_chats`]), and the app's warm
//! Hubs ([`HubPool`]).
mod controller;
mod history;
mod hub_pool;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod projection;
mod transcript_cache;

pub use controller::{Hub, INSTALLATION_ID, LABEL, storage_dir};
pub use history::{ComputerChat, HostedHistory, computer_chats};
pub use hub_pool::HubPool;
pub(crate) use port::map_run;
// Test doubles and probes the app's tests drive too.
#[cfg(any(test, feature = "test-support"))]
pub use controller::CloudAgentState;
#[cfg(any(test, feature = "test-support"))]
pub use port::{CloudAgentSessionPort, error_diagnostic_lines, error_label_key};
#[allow(unused_imports)]
pub use port::{CloudHostedSessionPort, HOSTED_ICON_KEY, HOSTED_RUNTIME_ID};
#[allow(unused_imports)]
pub use projection::project_cloud_agent_runs_with_context;
pub use transcript_cache::clear_memory as clear_transcript_memory;
