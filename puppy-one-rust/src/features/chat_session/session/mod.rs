//! The chat's one session client: everything about a conversation that does
//! not depend on which machine runs it — sending a turn (with its request id,
//! checking a lost receipt before sending again), stopping, approvals and
//! questions, retrying, following events by sequence, and folding them into
//! the shared Agent display. It talks to machines only through
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort);
//! the ports live in `features/session_ports`.
mod client;
mod references;
mod state;
mod turn;

pub use client::UnifiedSessionController;
pub use references::{Adding, ReferencesAdded, WorkspaceEntry};
pub use state::UnifiedSessionState;
