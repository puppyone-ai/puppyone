//! The person's cloud computer behind
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort)
//! (ADR-025 decision A).
//!
//! Every new cloud computer runs a PuppyOne Host: it enrolls itself as a
//! device of the computer's owner and keeps the Agent CLIs the Cloud pins
//! installed (Claude Code, Codex, GitHub Copilot). A chat with one of them is
//! that computer's chat, like one on any other computer of the person's:
//! Channel 1 through the Cloud's relay
//! ([`LazyRemoteAgentSessionPort`](super::remote_host::LazyRemoteAgentSessionPort)).
//! [`CloudComputerSessionPort`] first wakes the computer and finds its Host
//! ([`reach()`]), then runs the chosen Agent there. A CLI signs in on the
//! computer in a terminal there
//! ([`sign_in_launcher`](crate::workspace::hosts::protocol::sign_in_launcher)).
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod reach;

pub use port::{AgentChoice, CloudComputerSessionPort};
pub use reach::{CloudComputerHost, Reach, reach};
// Waking the computer (moves here with the rest of its lifecycle).
pub use super::cloud_byo::agent_compute::Pace;
