//! The chat's one session client: everything about a conversation that does
//! not depend on which machine runs it — sending a turn (with its request id
//! the machine dedupes on), stopping, approvals and questions, retrying,
//! following the session's display by revision (`display.rs`), the draft's
//! references, and what every History shares. It talks to machines only through
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort);
//! machine protocols live in `server_access/agent`.
mod client;
mod computer;
mod controls;
mod display;
mod history;
#[cfg(test)]
#[path = "../../../../../tests/regression/chat/integration/po_client/application/chat/session/tests.rs"]
mod integration_tests;
mod presentation;
mod references;
mod state;
mod turn;

pub use client::UnifiedSessionController;
pub use computer::ComputerSelection;
pub use controls::{ReplyReceipts, ReplyTarget};
pub use history::{HISTORY_LIMIT, HistoryLoad, PortHistory, history_row, history_state};
pub use presentation::{ActivityRow, Delivery, Outgoing, SessionPresentation, SessionProgress};
pub use references::{Adding, ReferencesAdded, WorkspaceEntry};
pub use state::{FailedSubmission, UnifiedSessionState};
