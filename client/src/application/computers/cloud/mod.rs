//! Coordinate Cloud wake, identity and history with an Agent session on the target Server.
//! The person's cloud computer behind
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort)
//! (ADR-025 decision A).
//!
//! Every new cloud computer runs a PuppyOne Server: it enrolls itself as a
//! device of the computer's owner and keeps the Agent CLIs the Cloud pins
//! installed (Claude Code, Codex, GitHub Copilot). A chat with one of them is
//! that computer's chat, like one on any other computer of the person's:
//! Channel 1 through the Cloud's relay
//! ([`LazyRemoteAgentSessionPort`](crate::server_access::agent::remote::LazyRemoteAgentSessionPort)).
//! [`CloudComputerSessionPort`] first wakes the computer and finds its Server
//! ([`reach()`]), then runs the chosen Agent there. A CLI signs in on the
//! computer in a terminal there
//! ([`sign_in_launcher`](crate::server_access::protocol::sign_in_launcher)).
//! [`ComputerAgents`] keeps what the apps know of each computer's Agents
//! (reached or not, what its Server runs, which sign-in is open) and
//! [`status_row`] says it under the composer.
mod agents;
pub mod cache;
mod catalog;
pub mod creation;
pub mod directory;
mod history;
mod observation;
mod presence;
pub use presence::{Presence, WorkspaceState, resolve_presence};
#[cfg(test)]
#[path = "../../../../../tests/regression/chat/integration/po_client/application/computers/cloud/tests.rs"]
mod integration_tests;
pub mod management;
mod port;
pub mod project;
pub mod projects;
mod reach;
mod status;
mod wake;

pub use agents::{
    Access, Computer, ComputerAgents, ComputerState, Done, Job, Observe, Readiness, SignIn, Step,
};
pub use catalog::{
    account_name, agent_icon_key, agent_label, built_in_agent, cloud_agent, cloud_agents,
    cloud_computer_agent, is_built_in_agent, plan_name,
};
pub use history::{SessionList, list_sessions, map_run_state, session_record_to_summary};
pub use observation::{ComputeStatus, Observation};
pub use port::{AgentChoice, CloudComputerSessionPort, SignedOut};
pub use reach::{CloudComputerEndpoint, Reach, SERVER_PHASE, is_missing_server, reach, reach_with};
pub use status::{StatusAction, StatusRow, StatusTone, status_row, status_row_for};
pub use wake::{
    Pace, WakeError, format_api_error, format_wake_error, open_and_wait_until_running_detailed,
};
