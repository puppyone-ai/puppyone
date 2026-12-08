//! This computer (`This Mac`): the Agent engine runs in this process
//! (`po-agent` behind the window's Agent host), and [`LocalHostSessionPort`]
//! hands its session to the chat through
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//!
//! The engine lives on the window's thread. The port only queues work for it
//! and keeps a copy of its latest state, so the chat reaches it from any
//! thread the way it reaches every other machine.
mod capabilities;
mod port;
mod snapshot;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;

pub use port::LocalHostSessionPort;
