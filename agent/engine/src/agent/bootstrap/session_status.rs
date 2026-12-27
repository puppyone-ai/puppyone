//! Coarse-grained session status observations for cross-machine visibility (P4).
//! Re-exported from `po-contracts` so clients do not need to link `po-agent`.
pub use crate::agent::contract::session_status::{
    ServerSessionState, SessionStatusObservation, derive_session_state,
};

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_agent/bootstrap/session_status.rs"]
mod unit_tests;
