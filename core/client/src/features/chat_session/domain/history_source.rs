//! Shared conversation-history source contract: where a History browser's
//! conversations come from. The Local Host's `ConversationHistoryController`
//! is one implementation; a Cloud target's session locator is another.
use crate::agent::contract::dto::{
    CatalogCoverage, RuntimeCatalogEntry, SessionDiscovery, SessionMetadata,
};
use crate::wake::Wake;

/// `NativeScanContinuation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeScanContinuation {
    pub cursor: String,
    pub scan_id: String,
}

/// `ConversationHistoryState`. Records keep their insertion order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConversationHistoryState {
    pub sessions: Vec<SessionMetadata>,
    pub runtimes: Vec<RuntimeCatalogEntry>,
    pub loading: bool,
    pub loaded: bool,
    pub refreshing: bool,
    pub loading_more: bool,
    pub next_cursors: Vec<(String, NativeScanContinuation)>,
    pub catalog_next_cursor: Option<String>,
    pub sources: Vec<(String, SessionDiscovery)>,
    pub catalog_coverage: Option<CatalogCoverage>,
    pub error: Option<String>,
}

impl ConversationHistoryState {
    /// `state.nextCursors[runtimeId]`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn next_cursor(&self, runtime_id: &str) -> Option<&NativeScanContinuation> {
        self.next_cursors
            .iter()
            .find(|(id, _)| id == runtime_id)
            .map(|(_, c)| c)
    }

    /// `state.sources[runtimeId]`.
    pub fn source(&self, runtime_id: &str) -> Option<&SessionDiscovery> {
        self.sources
            .iter()
            .find(|(id, _)| id == runtime_id)
            .map(|(_, s)| s)
    }
}

/// Where a [`crate::features::chat_session::HistoryBrowser`]'s conversations come from.
pub trait ConversationHistorySource {
    fn snapshot(&self) -> ConversationHistoryState;
    /// Discovery has the user's permission (`active`).
    fn activate(&self);
    fn refresh(&self);
    /// The next page, where the source pages.
    fn load_more(&self) {}
    /// Rings `wake` after every change until the returned cleanup runs.
    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()>;
}
