//! Portable contracts for requests to a PuppyOne Server, including Web clients.
pub mod access;
pub mod agent_session;
pub mod protocol;

use protocol::status;

/// A failure as the editor understands it: the code, its HTTP-like status,
/// and whether a mutation may have been applied anyway (never replay it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerError {
    pub code: String,
    pub status: u16,
    pub outcome_unknown: bool,
}
impl ServerError {
    pub fn new(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            status: status(code),
            outcome_unknown: false,
        }
    }
    pub fn lost(mutating: bool) -> Self {
        Self {
            outcome_unknown: mutating,
            ..Self::new("network_unavailable")
        }
    }
}
impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}
impl std::error::Error for ServerError {}
