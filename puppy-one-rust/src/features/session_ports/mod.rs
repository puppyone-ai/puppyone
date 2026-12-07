//! Session ports: every way a chat reaches a machine, behind the one
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort)
//! interface.
//!
//! The chat's single session client (`features/chat_session/session`) only
//! talks to that interface; each module here implements it for one kind of
//! machine and owns nothing but the way there and back:
//! - [`local`]: this computer's in-process `po-agent` host;
//! - [`remote_host`]: another computer over SSH;
//! - [`cloud_hosted`]: PuppyOne Cloud's hosted Agent (`cloud-pi`);
//! - [`cloud_byo`]: a personal cloud computer running the user's own CLI Agent;
//! - [`memory`]: an in-memory reference implementation for tests.
//!
//! `conformance` runs one behaviour suite against every implementation.
pub mod cloud_byo;
pub mod cloud_hosted;
#[cfg(test)]
mod conformance;
pub mod local;
pub mod memory;
pub mod remote_host;
