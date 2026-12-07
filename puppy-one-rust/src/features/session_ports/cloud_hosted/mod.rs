//! PuppyOne Cloud hosted Agent (`cloud-pi`) behind [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort):
//! the target [`Hub`] (connection, Agents, history catalog), the per-tab
//! [`controller`] (durable receipts, sequence-resumed event reads, Stop and
//! approvals against the exact run) and the [`port`] that exposes them.
mod controller;
mod port;

pub use controller::{Hub, INSTALLATION_ID, LABEL, storage_dir};
#[cfg(test)]
pub(crate) use controller::CloudAgentState;
#[allow(unused_imports)]
pub use port::{
    CloudAgentSessionPort, CloudHostedSessionPort, HOSTED_ICON_KEY, HOSTED_RUNTIME_ID,
};
pub(crate) use port::map_run;
#[cfg(test)]
pub(crate) use port::*;
