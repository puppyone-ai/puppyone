//! PuppyOne Cloud hosted Agent (`cloud-pi`) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort):
//! the target [`Hub`] (connection, Agents, history catalog), the per-tab
//! [`controller`] (durable receipts, sequence-resumed event reads, Stop and
//! approvals against the exact run), the [`port`] that exposes them, and
//! the Cloud's History ([`HostedHistory`]) over where it keeps its sessions.
mod controller;
mod history;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod projection;
mod transcript_cache;

#[cfg(test)]
pub(crate) use controller::CloudAgentState;
pub use controller::{Hub, INSTALLATION_ID, LABEL, storage_dir};
pub use history::HostedHistory;
pub(crate) use port::map_run;
#[cfg(test)]
pub(crate) use port::*;
#[allow(unused_imports)]
pub use port::{CloudAgentSessionPort, CloudHostedSessionPort, HOSTED_ICON_KEY, HOSTED_RUNTIME_ID};
#[allow(unused_imports)]
pub use projection::{project_cloud_agent_runs, project_cloud_agent_runs_with_context};
pub(crate) use transcript_cache::clear_memory as clear_transcript_memory;
