//! The collaborators `createAgentService` is composed from. The product
//! passes duck-typed objects (`sessionCache`, `conversationCatalog`,
//! `attachmentStore`) and probes optional methods with
//! `typeof x.method === "function"`; here each is a trait whose optional
//! methods are named by `supports`.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use futures_util::future::LocalBoxFuture;
use serde_json::Value;
use std::rc::Rc;

pub type Pending<T> = LocalBoxFuture<'static, AgentResult<T>>;

fn unsupported<T: 'static>(method: &'static str) -> Pending<T> {
    Box::pin(async move { Err(AgentError::new(format!("{method} is unavailable."))) })
}

/// Called by a catalog write between validation and publication; failing
/// it abandons the write (`guard()`).
pub type Guard = Rc<dyn Fn() -> AgentResult<()>>;

/// `sessionCache` (the session repository in production).
pub trait SessionCache {
    /// Whether an optional method exists (`bindNative`, `markUnavailable`).
    fn supports(&self, _method: &str) -> bool {
        false
    }
    /// `cache.save(record, { promoteCatalog })`.
    fn save(&self, record: Value, promote_catalog: bool) -> Pending<()>;
    /// `cache.findById(sessionId, workspaceRoot)`.
    fn find_by_id(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<Value>>;
    /// `cache.findLatest(workspaceRoot, runtimeId)`.
    fn find_latest(
        &self,
        workspace_root: String,
        runtime_id: Option<String>,
    ) -> Pending<Option<Value>>;
    /// `cache.list(workspaceRoot, options)`.
    #[cfg(test)]
    fn list(&self, workspace_root: String, options: Value) -> Pending<Vec<Value>>;
    /// `cache.archive(sessionId, archivedAt)`.
    fn archive(&self, session_id: String, archived_at: String) -> Pending<()>;
    /// Clears archived state for `session_id`.
    fn unarchive(&self, _session_id: String) -> Pending<()> {
        Box::pin(async { Ok(()) })
    }
    /// `cache.remove(sessionId)`.
    fn remove(&self, session_id: String) -> Pending<()>;
    /// `cache.bindNative(record)`: the bound record.
    fn bind_native(&self, _record: Value) -> Pending<Value> {
        unsupported("bindNative")
    }
    /// `cache.markUnavailable(sessionId)`.
    fn mark_unavailable(&self, _session_id: String) -> Pending<()> {
        unsupported("markUnavailable")
    }
    /// `cache.historyCatalog`.
    fn history_catalog(&self) -> Option<Rc<dyn HistoryCatalog>> {
        None
    }
}

/// The metadata-only History catalog operations (`historyCatalog`).
pub trait HistoryCatalog {
    /// Whether `listPage` exists.
    fn supports_list_page(&self) -> bool {
        false
    }
    /// `catalog.listPage(workspaceRoot, options)`.
    fn list_page(&self, _workspace_root: String, _options: Value) -> Pending<Value> {
        unsupported("listPage")
    }
    /// `catalog.list(workspaceRoot, options)`.
    fn list(&self, workspace_root: String, options: Value) -> Pending<Vec<Value>>;
    /// `catalog.getRevision()`.
    fn get_revision(&self) -> Pending<i64>;
    /// `catalog.getCoverage()`.
    fn get_coverage(&self) -> Pending<Value>;
    /// `catalog.applyNativePage({ entries, scope, reconcileMissing, guard })`.
    fn apply_native_page(
        &self,
        entries: Vec<Value>,
        scope: Value,
        reconcile_missing: bool,
        guard: Guard,
    ) -> Pending<Value>;
}

/// The attachment staging store the service and IPC use.
pub trait AttachmentStore {
    /// Whether an optional method exists.
    fn supports(&self, method: &str) -> bool;
    /// `store.releaseLease({ ownerId, workspaceRoot, tokens, leaseId })`.
    fn release_lease(&self, _request: Value) -> Pending<()> {
        unsupported("releaseLease")
    }
    /// `store.revokeLeased(...)`, falling back to `store.revoke(...)`.
    fn revoke(&self, _request: Value) -> Pending<Value> {
        unsupported("revoke")
    }
    /// `store.revokeOwner(ownerId)`.
    fn revoke_owner(&self, _owner_id: u64) -> Pending<()> {
        unsupported("revokeOwner")
    }
    /// `store.revokeWorkspace(ownerId, workspaceRoot)`.
    #[cfg(test)]
    fn revoke_workspace(&self, _owner_id: u64, _workspace_root: String) -> Pending<()> {
        unsupported("revokeWorkspace")
    }
    /// `store.close()`.
    fn close(&self) -> Pending<()> {
        Box::pin(async { Ok(()) })
    }
}

/// `logger`.
pub trait Logger {
    fn warn(&self, message: &str, detail: Value);
}

/// Health state of the local durable chat records store (`chats.sqlite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatRecordStoreHealth {
    /// Read-write SQLite database is healthy.
    Ready,
    /// Database schema version is newer than this binary; opened read-only.
    ReadOnlyNewerSchema { db_version: u32, app_version: u32 },
    /// Database could not be opened or encountered a storage failure.
    Unavailable { reason: String },
}

impl ChatRecordStoreHealth {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }
}

/// One row of the `sessions` table in `chats.sqlite`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSessionRecord {
    pub id: String,
    pub workspace_root: String,
    pub provider_id: String,
    pub provider_session_id: Option<String>,
    pub title: String,
    /// `TitleSource::as_str()`: a user rename is never overwritten by an
    /// automatic summary after a restart.
    pub title_source: String,
    pub model: Option<String>,
    /// Routing selection handed back to the resolver on resume
    /// (`selectedEffort`, `selectedMode`, `modelBindingRevision`,
    /// `capabilityRevision`, … with the catalog's key names). Always an object.
    pub selection: Value,
    /// Sticky: a conversation started for another computer runs sandboxed for
    /// good. Writers can raise it, never lower it.
    pub sandboxed: bool,
    /// Native history source scope; resume is refused when it changed
    /// (`HISTORY_SOURCE_CHANGED`).
    pub source_scope_id: Option<String>,
    pub last_state: String,
    pub last_sequence: i64,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    pub deleted_at: Option<String>,
}

/// Partial update applied to mutable columns of a `sessions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatSessionPatch {
    pub provider_session_id: Option<Option<String>>,
    pub title: Option<String>,
    pub title_source: Option<String>,
    pub model: Option<Option<String>>,
    pub selection: Option<Value>,
    /// `Some(true)` raises the sticky flag; `Some(false)` never lowers it.
    pub sandboxed: Option<bool>,
    pub source_scope_id: Option<Option<String>>,
    pub last_state: Option<String>,
    pub updated_at: Option<String>,
    pub archived_at: Option<Option<String>>,
    pub deleted_at: Option<Option<String>>,
}

/// One row of the `events` table in `chats.sqlite`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatEventRecord {
    pub session_id: String,
    pub sequence: i64,
    pub schema_version: i64,
    pub kind: String,
    pub turn_id: Option<String>,
    pub item_id: Option<String>,
    pub emitted_at: String,
    pub envelope: Value,
}

/// Query filters for paging `sessions` in `chats.sqlite`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChatSessionsQuery {
    pub workspace_root: Option<String>,
    pub provider_id: Option<String>,
    pub include_archived: bool,
    /// Also return soft-deleted rows (native discovery must not resurrect a
    /// conversation the user deleted).
    pub include_deleted: bool,
    pub limit: Option<usize>,
    pub offset: usize,
}

/// A session header paired with its ordered recorded events.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedChatRecord {
    pub session: ChatSessionRecord,
    pub events: Vec<ChatEventRecord>,
}

/// Durable chat-records port consumed by `AgentEventJournal`, session lifecycle,
/// and history queries (implemented by `ChatRecordStore` over `chats.sqlite`).
pub trait ChatRecords {
    /// Sidebar membership is optional on older ServerConnections and cloud history.
    fn history_only(&self, _root: String) -> Pending<std::collections::HashSet<String>> {
        Box::pin(async { Ok(Default::default()) })
    }

    /// Cached availability state of the underlying store.
    fn health(&self) -> ChatRecordStoreHealth;

    /// A network store can reconnect on the next scheduled write.
    fn can_reconnect(&self) -> bool {
        false
    }

    /// Ensures a `sessions` row exists for a new conversation.
    fn create_session(&self, session: ChatSessionRecord) -> Pending<()>;

    /// Updates mutable metadata on an existing `sessions` row.
    fn update_session(&self, session_id: String, patch: ChatSessionPatch) -> Pending<()>;

    /// Atomically appends a contiguous batch of events starting at
    /// `start_sequence` (1-based) and updates `sessions.last_sequence` /
    /// `updated_at` (plus any metadata patch) in one transaction.
    /// Re-submitting the exact same batch at `start_sequence` is idempotent.
    fn append_events(
        &self,
        session_id: String,
        start_sequence: i64,
        events: Vec<Value>,
        session_patch: Option<ChatSessionPatch>,
    ) -> Pending<i64>;

    /// Reads one non-deleted session row by id (optionally scoped to `workspace_root`).
    fn get_session(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<ChatSessionRecord>>;

    /// Reads a non-deleted session and all its events ordered by `sequence ASC`.
    fn load_session_with_events(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<LoadedChatRecord>>;

    /// Lists non-deleted sessions ordered by `updated_at DESC`.
    fn list_sessions(&self, query: ListChatSessionsQuery) -> Pending<Vec<ChatSessionRecord>>;

    /// Finds a non-deleted session bound to `(provider_id, provider_session_id)`.
    fn find_by_provider_session(
        &self,
        provider_id: String,
        provider_session_id: String,
    ) -> Pending<Option<ChatSessionRecord>>;

    /// Marks a session archived (`archived_at = timestamp`).
    fn archive_session(&self, session_id: String, archived_at: String) -> Pending<()>;

    /// Soft-deletes a session (`deleted_at = timestamp`).
    fn soft_delete_session(&self, session_id: String, deleted_at: String) -> Pending<()>;

    /// Hard-deletes an uncommitted/aborted session (`removePersistence: true`).
    fn purge_session(&self, session_id: String) -> Pending<()>;

    /// Flushes pending writes and shuts down the store worker cleanly.
    fn close(&self) -> Pending<()> {
        Box::pin(async { Ok(()) })
    }
}

/// The default logger: diagnostics go to standard error.
pub struct ConsoleLogger;

impl Logger for ConsoleLogger {
    fn warn(&self, message: &str, detail: Value) {
        if detail.is_null() {
            po_platform::diagnosticln!("{message}");
        } else {
            po_platform::diagnosticln!("{message} {detail}");
        }
    }
}
