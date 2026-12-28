//! Single-writer SQLite store for local durable chat records
//! (`<user_data>/agent-runtime/chats.sqlite`).
//!
//! Architecture (ADR-026 / `chat-records.md` §5):
//! - Exactly one dedicated worker thread owns the SQLite connection so UI and
//!   host async event loops never block on disk I/O and writes are strictly
//!   serialized.
//! - Events are append-only with contiguous 1-based `sequence` numbers per
//!   session. Submitting the exact same batch at the same `start_sequence` is
//!   idempotent.
//! - Opening failures (corrupt file, unwritable path, disk full) and newer
//!   schema versions degrade gracefully: diagnostics are logged, `health()`
//!   reports the degraded status, and chat continues unblocked.
use super::chat_record_migrations::{
    Migration, OpenOutcome, open_and_migrate, open_and_migrate_with,
};
use crate::agent::application::ports::{
    ChatEventRecord, ChatRecordStoreHealth, ChatRecords, ChatSessionPatch, ChatSessionRecord,
    ListChatSessionsQuery, LoadedChatRecord, Pending,
};
use crate::agent::contract::session_port::ChatComputer;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::clock;
use crate::rusqlite::{self, Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{mpsc, oneshot};

use super::chat_directory::{self, ChatKey, DirectoryChanges};

/// A native session can precede its first transcript write. Keep this mapping
/// independent of the event log, scoped like the Server's session admissions.
pub enum ComputerEdit {
    Read,
    Replace(crate::agent::contract::session_port::ChatComputerUpdate),
}

enum Command {
    Computer {
        scope: String,
        session: String,
        edit: ComputerEdit,
        reply: oneshot::Sender<AgentResult<Vec<ChatComputer>>>,
    },
    Projects {
        expected: Option<i64>,
        edits: Vec<crate::agent::contract::chat_directory::ProjectEdit>,
        reply: oneshot::Sender<AgentResult<Option<super::chat_projects::ProjectData>>>,
    },
    HistoryOnly {
        root: String,
        reply: oneshot::Sender<AgentResult<std::collections::HashSet<String>>>,
    },
    Directory {
        edits: Vec<(ChatKey, bool)>,
        after: i64,
        reply: oneshot::Sender<AgentResult<DirectoryChanges>>,
    },
    CreateSession {
        session: ChatSessionRecord,
        reply: oneshot::Sender<AgentResult<()>>,
    },
    UpdateSession {
        session_id: String,
        patch: ChatSessionPatch,
        reply: oneshot::Sender<AgentResult<()>>,
    },
    AppendEvents {
        session_id: String,
        start_sequence: i64,
        events: Vec<Value>,
        session_patch: Option<ChatSessionPatch>,
        reply: oneshot::Sender<AgentResult<i64>>,
    },
    GetSession {
        session_id: String,
        workspace_root: Option<String>,
        reply: oneshot::Sender<AgentResult<Option<ChatSessionRecord>>>,
    },
    LoadSessionWithEvents {
        session_id: String,
        workspace_root: Option<String>,
        reply: oneshot::Sender<AgentResult<Option<LoadedChatRecord>>>,
    },
    ListSessions {
        query: ListChatSessionsQuery,
        reply: oneshot::Sender<AgentResult<Vec<ChatSessionRecord>>>,
    },
    FindByProviderSession {
        provider_id: String,
        provider_session_id: String,
        reply: oneshot::Sender<AgentResult<Option<ChatSessionRecord>>>,
    },
    ArchiveSession {
        session_id: String,
        archived_at: String,
        reply: oneshot::Sender<AgentResult<()>>,
    },
    SoftDeleteSession {
        session_id: String,
        deleted_at: String,
        reply: oneshot::Sender<AgentResult<()>>,
    },
    PurgeSession {
        session_id: String,
        reply: oneshot::Sender<AgentResult<()>>,
    },
    Close {
        reply: oneshot::Sender<()>,
    },
}

/// What the worker is asked to do for one store.
enum Job {
    Open {
        store: u64,
        path: PathBuf,
        migrations: Option<Vec<Migration>>,
        health: Arc<Mutex<ChatRecordStoreHealth>>,
        changes: tokio::sync::watch::Sender<i64>,
        opened: std::sync::mpsc::Sender<()>,
    },
    /// Boxed: some commands carry a whole session row.
    Run { store: u64, command: Box<Command> },
    /// The store was dropped: close its connection.
    Forget { store: u64 },
}

/// The one worker thread that serves every store in this process. The app
/// opens one store per Agent engine; a test process opens many, and a thread
/// for each would add up. `None` when the thread could not start.
fn worker() -> Option<mpsc::UnboundedSender<Job>> {
    static WORKER: OnceLock<Option<mpsc::UnboundedSender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (jobs, mut rx) = mpsc::unbounded_channel::<Job>();
            let spawned = std::thread::Builder::new()
                .name("puppyone-chat-records".into())
                .spawn(move || {
                    let mut stores: HashMap<u64, WorkerState> = HashMap::new();
                    while let Some(job) = rx.blocking_recv() {
                        match job {
                            Job::Open {
                                store,
                                path,
                                migrations,
                                health,
                                changes,
                                opened,
                            } => {
                                let state = open_state(&path, migrations.as_deref(), health, changes);
                                stores.insert(store, state);
                                let _ = opened.send(());
                            }
                            // A closed or forgotten store has no state: the
                            // command's reply drops and the caller sees the
                            // worker stopped.
                            Job::Run { store, command } => {
                                if let Some(state) = stores.get_mut(&store)
                                    && !state.handle(*command)
                                {
                                    stores.remove(&store);
                                }
                            }
                            Job::Forget { store } => {
                                stores.remove(&store);
                            }
                        }
                    }
                });
            match spawned {
                Ok(_) => Some(jobs),
                Err(error) => {
                    po_platform::diagnosticln!(
                        "puppyone chat records unavailable: Unable to start chat records worker thread: {error}"
                    );
                    None
                }
            }
        })
        .clone()
}

/// Opens (and migrates) one store's database on the worker thread.
fn open_state(
    path: &std::path::Path,
    migrations: Option<&[Migration]>,
    health: Arc<Mutex<ChatRecordStoreHealth>>,
    changes: tokio::sync::watch::Sender<i64>,
) -> WorkerState {
    let open_result = match migrations {
        Some(migrations) => open_and_migrate_with(path, migrations),
        None => open_and_migrate(path),
    };
    let (conn, writable) = match open_result {
        Ok(OpenOutcome::ReadWrite {
            conn,
            migrated_from,
            ..
        }) => {
            if let Some(from) = migrated_from {
                po_platform::diagnosticln!(
                    "puppyone chat records migrated {} from schema v{from}",
                    path.display()
                );
            }
            (Some(conn), true)
        }
        Ok(OpenOutcome::ReadOnlyNewerSchema {
            conn,
            db_version,
            app_version,
        }) => {
            po_platform::diagnosticln!(
                "puppyone chat records opened read-only ({}): database schema v{db_version} is newer than app schema v{app_version}",
                path.display()
            );
            set_health(
                &health,
                ChatRecordStoreHealth::ReadOnlyNewerSchema {
                    db_version,
                    app_version,
                },
            );
            (Some(conn), false)
        }
        Err(error) => {
            po_platform::diagnosticln!(
                "puppyone chat records unavailable ({}): {}",
                path.display(),
                error.message
            );
            set_health(
                &health,
                ChatRecordStoreHealth::Unavailable {
                    reason: error.message,
                },
            );
            (None, false)
        }
    };
    WorkerState {
        conn,
        writable,
        health,
        changes,
    }
}

struct Inner {
    changes: tokio::sync::watch::Receiver<i64>,
    id: u64,
    jobs: Option<mpsc::UnboundedSender<Job>>,
    health: Arc<Mutex<ChatRecordStoreHealth>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Forget { store: self.id });
        }
    }
}

/// Sole reader/writer of `<user_data>/agent-runtime/chats.sqlite`.
#[derive(Clone)]
pub struct ChatRecordStore(Arc<Inner>);

impl ChatRecordStore {
    pub fn chat_computer(
        &self,
        scope: String,
        session: String,
        edit: ComputerEdit,
    ) -> Pending<Vec<ChatComputer>> {
        self.send_request(|reply| Command::Computer {
            scope,
            session,
            edit,
            reply,
        })
    }

    pub fn project_changes(&self) -> tokio::sync::watch::Receiver<i64> {
        let mut changes = self.0.changes.clone();
        changes.mark_unchanged();
        changes
    }

    pub fn projects(
        &self,
        expected: Option<i64>,
        edits: Vec<crate::agent::contract::chat_directory::ProjectEdit>,
    ) -> Pending<Option<super::chat_projects::ProjectData>> {
        self.send_request(|reply| Command::Projects {
            expected,
            edits,
            reply,
        })
    }

    /// Local owner only. Edits are queued on the chat writer before returning.
    pub fn sync_directory(
        &self,
        edits: Vec<(ChatKey, bool)>,
        after: i64,
    ) -> Pending<DirectoryChanges> {
        self.send_request(|reply| Command::Directory {
            edits,
            after,
            reply,
        })
    }

    /// Opens or creates `chats.sqlite` on its dedicated worker thread.
    /// Never fails fatally: if opening or migration fails, logs a diagnostic
    /// and returns a degraded store whose `health()` is `Unavailable`.
    pub fn open(path: PathBuf) -> Self {
        Self::open_inner(path, None)
    }

    /// Opens `chats.sqlite` with an explicit migration chain (for tests).
    #[cfg(test)]
    pub fn open_with_migrations(path: PathBuf, migrations: Vec<Migration>) -> Self {
        Self::open_inner(path, Some(migrations))
    }

    fn open_inner(path: PathBuf, custom_migrations: Option<Vec<Migration>>) -> Self {
        static NEXT_STORE: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_STORE.fetch_add(1, Ordering::Relaxed);
        let health = Arc::new(Mutex::new(ChatRecordStoreHealth::Ready));
        let jobs = worker();
        let (changed, changes) = tokio::sync::watch::channel(0);
        match &jobs {
            Some(jobs) => {
                let (opened, wait) = std::sync::mpsc::channel::<()>();
                let sent = jobs.send(Job::Open {
                    store: id,
                    path,
                    migrations: custom_migrations,
                    health: health.clone(),
                    changes: changed,
                    opened,
                });
                if sent.is_ok() {
                    let _ = wait.recv();
                }
            }
            None => set_health(
                &health,
                ChatRecordStoreHealth::Unavailable {
                    reason: "Unable to start chat records worker thread.".into(),
                },
            ),
        }
        Self(Arc::new(Inner {
            id,
            jobs,
            health,
            changes,
        }))
    }

    /// Returns the store's current health status.
    pub fn health(&self) -> ChatRecordStoreHealth {
        self.0.health.lock().map(|h| h.clone()).unwrap_or_else(|_| {
            ChatRecordStoreHealth::Unavailable {
                reason: "Chat records health lock poisoned.".into(),
            }
        })
    }

    fn send_request<T: 'static>(
        &self,
        build: impl FnOnce(oneshot::Sender<AgentResult<T>>) -> Command,
    ) -> Pending<T> {
        let (reply, rx) = oneshot::channel();
        let sent = self.0.jobs.as_ref().is_some_and(|jobs| {
            jobs.send(Job::Run {
                store: self.0.id,
                command: Box::new(build(reply)),
            })
            .is_ok()
        });
        if !sent {
            return Box::pin(async {
                Err(AgentError::new("Chat records store worker is closed."))
            });
        }
        Box::pin(async move {
            rx.await
                .unwrap_or_else(|_| Err(AgentError::new("Chat records store worker stopped.")))
        })
    }
}

impl ChatRecords for ChatRecordStore {
    fn history_only(&self, root: String) -> Pending<std::collections::HashSet<String>> {
        self.send_request(|reply| Command::HistoryOnly { root, reply })
    }

    fn health(&self) -> ChatRecordStoreHealth {
        ChatRecordStore::health(self)
    }

    fn create_session(&self, session: ChatSessionRecord) -> Pending<()> {
        self.send_request(|reply| Command::CreateSession { session, reply })
    }

    fn update_session(&self, session_id: String, patch: ChatSessionPatch) -> Pending<()> {
        self.send_request(|reply| Command::UpdateSession {
            session_id,
            patch,
            reply,
        })
    }

    fn append_events(
        &self,
        session_id: String,
        start_sequence: i64,
        events: Vec<Value>,
        session_patch: Option<ChatSessionPatch>,
    ) -> Pending<i64> {
        self.send_request(|reply| Command::AppendEvents {
            session_id,
            start_sequence,
            events,
            session_patch,
            reply,
        })
    }

    fn get_session(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<ChatSessionRecord>> {
        self.send_request(|reply| Command::GetSession {
            session_id,
            workspace_root,
            reply,
        })
    }

    fn load_session_with_events(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<LoadedChatRecord>> {
        self.send_request(|reply| Command::LoadSessionWithEvents {
            session_id,
            workspace_root,
            reply,
        })
    }

    fn list_sessions(&self, query: ListChatSessionsQuery) -> Pending<Vec<ChatSessionRecord>> {
        self.send_request(|reply| Command::ListSessions { query, reply })
    }

    fn find_by_provider_session(
        &self,
        provider_id: String,
        provider_session_id: String,
    ) -> Pending<Option<ChatSessionRecord>> {
        self.send_request(|reply| Command::FindByProviderSession {
            provider_id,
            provider_session_id,
            reply,
        })
    }

    fn archive_session(&self, session_id: String, archived_at: String) -> Pending<()> {
        self.send_request(|reply| Command::ArchiveSession {
            session_id,
            archived_at,
            reply,
        })
    }

    fn soft_delete_session(&self, session_id: String, deleted_at: String) -> Pending<()> {
        self.send_request(|reply| Command::SoftDeleteSession {
            session_id,
            deleted_at,
            reply,
        })
    }

    fn purge_session(&self, session_id: String) -> Pending<()> {
        self.send_request(|reply| Command::PurgeSession { session_id, reply })
    }

    fn close(&self) -> Pending<()> {
        let (reply, rx) = oneshot::channel();
        let sent = self.0.jobs.as_ref().is_some_and(|jobs| {
            jobs.send(Job::Run {
                store: self.0.id,
                command: Box::new(Command::Close { reply }),
            })
            .is_ok()
        });
        if !sent {
            return Box::pin(async { Ok(()) });
        }
        Box::pin(async move {
            let _ = rx.await;
            Ok(())
        })
    }
}

struct WorkerState {
    changes: tokio::sync::watch::Sender<i64>,
    conn: Option<Connection>,
    writable: bool,
    health: Arc<Mutex<ChatRecordStoreHealth>>,
}

impl WorkerState {
    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Projects {
                expected,
                edits,
                reply,
            } => {
                let result = self
                    .with_writer(|conn| Ok(super::chat_projects::sync(conn, expected, &edits)?));
                let _ = reply.send(result);
            }
            Command::HistoryOnly { root, reply } => {
                let result = match self.conn.as_ref() {
                    Some(conn) => chat_directory::history_only(conn, &root)
                        .map_err(|e| AgentError::new(e.to_string())),
                    None => Ok(Default::default()),
                };
                let _ = reply.send(result);
            }
            Command::Computer {
                scope,
                session,
                edit,
                reply,
            } => {
                let result = self.with_writer(|conn| db_computer(conn, &scope, &session, edit));
                let _ = reply.send(result);
            }
            Command::Directory {
                edits,
                after,
                reply,
            } => {
                let result = if edits.is_empty() {
                    self.conn
                        .as_mut()
                        .ok_or_else(|| AgentError::new("Directory unavailable."))
                        .and_then(|conn| {
                            chat_directory::sync(conn, &edits, after, None)
                                .map_err(|e| AgentError::new(e.to_string()))
                        })
                } else {
                    self.with_writer(|conn| Ok(chat_directory::sync(conn, &edits, after, None)?))
                };
                let _ = reply.send(result);
            }
            Command::CreateSession { session, reply } => {
                let result = self.with_writer(|conn| db_create_session(conn, &session));
                let _ = reply.send(result);
            }
            Command::UpdateSession {
                session_id,
                patch,
                reply,
            } => {
                let result = self.with_writer(|conn| db_update_session(conn, &session_id, &patch));
                let _ = reply.send(result);
            }
            Command::AppendEvents {
                session_id,
                start_sequence,
                events,
                session_patch,
                reply,
            } => {
                let result = self.with_writer(|conn| {
                    db_append_events(
                        conn,
                        &session_id,
                        start_sequence,
                        &events,
                        session_patch.as_ref(),
                    )
                });
                let _ = reply.send(result);
            }
            Command::GetSession {
                session_id,
                workspace_root,
                reply,
            } => {
                let result = match self.conn.as_ref() {
                    Some(conn) => db_get_session(conn, &session_id, workspace_root.as_deref()),
                    None => Ok(None),
                };
                let _ = reply.send(result);
            }
            Command::LoadSessionWithEvents {
                session_id,
                workspace_root,
                reply,
            } => {
                let result = match self.conn.as_ref() {
                    Some(conn) => {
                        db_load_session_with_events(conn, &session_id, workspace_root.as_deref())
                    }
                    None => Ok(None),
                };
                let _ = reply.send(result);
            }
            Command::ListSessions { query, reply } => {
                let result = match self.conn.as_ref() {
                    Some(conn) => db_list_sessions(conn, &query),
                    None => Ok(Vec::new()),
                };
                let _ = reply.send(result);
            }
            Command::FindByProviderSession {
                provider_id,
                provider_session_id,
                reply,
            } => {
                let result = match self.conn.as_ref() {
                    Some(conn) => {
                        db_find_by_provider_session(conn, &provider_id, &provider_session_id)
                    }
                    None => Ok(None),
                };
                let _ = reply.send(result);
            }
            Command::ArchiveSession {
                session_id,
                archived_at,
                reply,
            } => {
                let patch = ChatSessionPatch {
                    archived_at: Some(Some(archived_at.clone())),
                    updated_at: Some(archived_at),
                    ..Default::default()
                };
                let result = self.with_writer(|conn| db_update_session(conn, &session_id, &patch));
                let _ = reply.send(result);
            }
            Command::SoftDeleteSession {
                session_id,
                deleted_at,
                reply,
            } => {
                let patch = ChatSessionPatch {
                    deleted_at: Some(Some(deleted_at.clone())),
                    updated_at: Some(deleted_at),
                    ..Default::default()
                };
                let result = self.with_writer(|conn| db_update_session(conn, &session_id, &patch));
                let _ = reply.send(result);
            }
            Command::PurgeSession { session_id, reply } => {
                let result = self.with_writer(|conn| db_purge_session(conn, &session_id));
                let _ = reply.send(result);
            }
            Command::Close { reply } => {
                self.conn = None;
                let _ = reply.send(());
                return false;
            }
        }
        true
    }

    fn with_writer<T>(
        &mut self,
        op: impl FnOnce(&mut Connection) -> Result<T, WriteError>,
    ) -> AgentResult<T> {
        if !self.writable {
            let health = self.health.lock().map(|h| h.clone()).unwrap_or_else(|_| {
                ChatRecordStoreHealth::Unavailable {
                    reason: "Chat records store is unavailable.".into(),
                }
            });
            let message = match health {
                ChatRecordStoreHealth::ReadOnlyNewerSchema {
                    db_version,
                    app_version,
                } => format!(
                    "Chat records database (schema v{db_version}) is newer than this app (v{app_version}) and is open read-only."
                ),
                ChatRecordStoreHealth::Unavailable { reason } => {
                    format!("Chat records store is unavailable: {reason}")
                }
                ChatRecordStoreHealth::Ready => "Chat records store is not writable.".into(),
            };
            return Err(AgentError::coded("CHAT_RECORDS_UNAVAILABLE", message));
        }
        let Some(conn) = self.conn.as_mut() else {
            return Err(AgentError::coded(
                "CHAT_RECORDS_UNAVAILABLE",
                "Chat records store is unavailable.",
            ));
        };
        let before = conn.total_changes();
        match op(conn) {
            Ok(value) => {
                if conn.total_changes() != before
                    && self.changes.receiver_count() > 1
                    && let Ok(rev) = super::chat_projects::revision(conn)
                {
                    self.changes.send_if_modified(|prev| {
                        if *prev == rev {
                            return false;
                        }
                        *prev = rev;
                        true
                    });
                }
                Ok(value)
            }
            Err(WriteError::Logic(message)) => Err(AgentError::new(message)),
            Err(WriteError::Storage(message)) => {
                po_platform::diagnosticln!("puppyone chat records write failed: {message}");
                set_health(
                    &self.health,
                    ChatRecordStoreHealth::Unavailable {
                        reason: message.clone(),
                    },
                );
                Err(AgentError::coded(
                    "CHAT_RECORDS_UNAVAILABLE",
                    format!("Chat records write failed: {message}"),
                ))
            }
        }
    }
}

pub(crate) enum WriteError {
    Logic(String),
    Storage(String),
}

impl From<rusqlite::Error> for WriteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

fn set_health(target: &Arc<Mutex<ChatRecordStoreHealth>>, next: ChatRecordStoreHealth) {
    if let Ok(mut guard) = target.lock() {
        *guard = next;
    }
}

fn db_create_session(conn: &mut Connection, session: &ChatSessionRecord) -> Result<(), WriteError> {
    if session.id.trim().is_empty() {
        return Err(WriteError::Logic("Session id cannot be empty.".into()));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO sessions (
            id, workspace_root, provider_id, provider_session_id,
            title, title_source, model, selection, sandboxed, source_scope_id,
            last_state, last_sequence,
            created_at, updated_at, archived_at, deleted_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
        ON CONFLICT(id) DO UPDATE SET
            provider_session_id = COALESCE(excluded.provider_session_id, sessions.provider_session_id),
            title = CASE WHEN sessions.title_source = 'custom' OR excluded.title = ''
                         THEN sessions.title ELSE excluded.title END,
            title_source = CASE WHEN sessions.title_source = 'custom' OR excluded.title = ''
                                THEN sessions.title_source ELSE excluded.title_source END,
            model = COALESCE(excluded.model, sessions.model),
            selection = excluded.selection,
            sandboxed = MAX(sessions.sandboxed, excluded.sandboxed),
            source_scope_id = COALESCE(excluded.source_scope_id, sessions.source_scope_id),
            last_state = excluded.last_state,
            updated_at = CASE WHEN excluded.updated_at > sessions.updated_at THEN excluded.updated_at ELSE sessions.updated_at END",
        params![
            session.id,
            session.workspace_root,
            session.provider_id,
            session.provider_session_id,
            session.title,
            session.title_source,
            session.model,
            selection_text(&session.selection),
            session.sandboxed,
            session.source_scope_id,
            session.last_state,
            session.last_sequence.max(0),
            session.created_at,
            session.updated_at,
            session.archived_at,
            session.deleted_at,
        ],
    )?;
    tx.commit()?;
    Ok(())
}

fn db_update_session(
    conn: &mut Connection,
    session_id: &str,
    patch: &ChatSessionPatch,
) -> Result<(), WriteError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    apply_session_patch_in_tx(&tx, session_id, patch)?;
    tx.commit()?;
    Ok(())
}

fn apply_session_patch_in_tx(
    tx: &rusqlite::Transaction<'_>,
    session_id: &str,
    patch: &ChatSessionPatch,
) -> Result<(), WriteError> {
    if let Some(provider_session_id) = &patch.provider_session_id {
        tx.execute(
            "UPDATE sessions SET provider_session_id = ?1 WHERE id = ?2",
            params![provider_session_id, session_id],
        )?;
    }
    // A queued metadata/event flush may predate a manual rename. Commit
    // provenance and text together, even when another Server owns the turn.
    if let Some(title) = patch.title.as_deref().filter(|t| !t.trim().is_empty()) {
        tx.execute(
            "UPDATE sessions SET title = ?1, title_source = COALESCE(?2, title_source)
             WHERE id = ?3 AND (title_source <> 'custom' OR ?2 = 'custom')",
            params![title, patch.title_source, session_id],
        )?;
    }
    if let Some(model) = &patch.model {
        tx.execute(
            "UPDATE sessions SET model = ?1 WHERE id = ?2",
            params![model, session_id],
        )?;
    }
    if let Some(selection) = &patch.selection {
        tx.execute(
            "UPDATE sessions SET selection = ?1 WHERE id = ?2",
            params![selection_text(selection), session_id],
        )?;
    }
    // Sticky: raised, never lowered.
    if patch.sandboxed == Some(true) {
        tx.execute(
            "UPDATE sessions SET sandboxed = 1 WHERE id = ?1",
            params![session_id],
        )?;
    }
    if let Some(source_scope_id) = &patch.source_scope_id {
        tx.execute(
            "UPDATE sessions SET source_scope_id = ?1 WHERE id = ?2",
            params![source_scope_id, session_id],
        )?;
    }
    if let Some(last_state) = &patch.last_state {
        tx.execute(
            "UPDATE sessions SET last_state = ?1 WHERE id = ?2",
            params![last_state, session_id],
        )?;
    }
    if let Some(updated_at) = &patch.updated_at {
        tx.execute(
            "UPDATE sessions SET updated_at = ?1 WHERE id = ?2 AND updated_at < ?1",
            params![updated_at, session_id],
        )?;
    }
    if let Some(archived_at) = &patch.archived_at {
        tx.execute(
            "UPDATE sessions SET archived_at = ?1 WHERE id = ?2",
            params![archived_at, session_id],
        )?;
    }
    if let Some(deleted_at) = &patch.deleted_at {
        tx.execute(
            "UPDATE sessions SET deleted_at = ?1 WHERE id = ?2",
            params![deleted_at, session_id],
        )?;
    }
    Ok(())
}

/// One event's columns, derived from its envelope (every records store
/// derives them here, local or remote).
pub(crate) struct PreparedEventRow {
    pub(crate) schema_version: i64,
    pub(crate) kind: String,
    pub(crate) turn_id: Option<String>,
    pub(crate) item_id: Option<String>,
    pub(crate) emitted_at: String,
    pub(crate) envelope_json: String,
}

pub(crate) fn prepare_event_row(event: &Value) -> Result<PreparedEventRow, WriteError> {
    let schema_version = event
        .get("schemaVersion")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let kind = event
        .get("type")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| WriteError::Logic("Event envelope missing string `type`.".into()))?
        .to_string();
    let turn_id = event
        .get("turnId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let item_id = event
        .get("itemId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let emitted_at = event
        .get("emittedAt")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(clock::now_iso);
    let envelope_json = serde_json::to_string(event)
        .map_err(|e| WriteError::Logic(format!("Failed to serialize event envelope: {e}")))?;
    Ok(PreparedEventRow {
        schema_version,
        kind,
        turn_id,
        item_id,
        emitted_at,
        envelope_json,
    })
}

fn db_append_events(
    conn: &mut Connection,
    session_id: &str,
    start_sequence: i64,
    events: &[Value],
    session_patch: Option<&ChatSessionPatch>,
) -> Result<i64, WriteError> {
    if start_sequence < 1 {
        return Err(WriteError::Logic(format!(
            "Event sequence must start at 1 or higher, got {start_sequence}."
        )));
    }
    let prepared: Vec<PreparedEventRow> = events
        .iter()
        .map(prepare_event_row)
        .collect::<Result<_, _>>()?;

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current_last: Option<i64> = tx
        .query_row(
            "SELECT last_sequence FROM sessions WHERE id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(current_last) = current_last else {
        return Err(WriteError::Logic(format!(
            "Cannot append events to unknown session: {session_id}"
        )));
    };

    if prepared.is_empty() {
        if let Some(patch) = session_patch {
            apply_session_patch_in_tx(&tx, session_id, patch)?;
        }
        tx.commit()?;
        return Ok(current_last);
    }

    if start_sequence > current_last + 1 {
        return Err(WriteError::Logic(format!(
            "Non-contiguous event sequence for {session_id}: expected {}, got {start_sequence}.",
            current_last + 1
        )));
    }

    let mut new_last = current_last;
    let mut latest_emitted: Option<String> = None;

    {
        let mut check_existing = tx.prepare(
            "SELECT kind, turn_id, item_id, envelope FROM events WHERE session_id = ?1 AND sequence = ?2",
        )?;
        let mut insert_event = tx.prepare(
            "INSERT INTO events (
                session_id, sequence, schema_version, kind, turn_id, item_id, emitted_at, envelope
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;

        for (offset, row) in prepared.iter().enumerate() {
            let seq = start_sequence + offset as i64;
            if seq <= current_last {
                let existing: Option<(String, Option<String>, Option<String>, String)> =
                    check_existing
                        .query_row(params![session_id, seq], |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                        })
                        .optional()?;
                match existing {
                    Some((kind, turn_id, item_id, envelope))
                        if kind == row.kind
                            && turn_id == row.turn_id
                            && item_id == row.item_id
                            && envelope == row.envelope_json =>
                    {
                        // Exact idempotent duplicate retry.
                        continue;
                    }
                    _ => {
                        return Err(WriteError::Logic(format!(
                            "Events are append-only: conflicting event at ({session_id}, {seq})."
                        )));
                    }
                }
            }
            if seq != new_last + 1 {
                return Err(WriteError::Logic(format!(
                    "Non-contiguous event sequence for {session_id}: expected {}, got {seq}.",
                    new_last + 1
                )));
            }
            insert_event.execute(params![
                session_id,
                seq,
                row.schema_version,
                row.kind,
                row.turn_id,
                row.item_id,
                row.emitted_at,
                row.envelope_json,
            ])?;
            new_last = seq;
            latest_emitted = Some(row.emitted_at.clone());
        }
    }

    if new_last != current_last {
        let updated_at = session_patch
            .and_then(|p| p.updated_at.clone())
            .or(latest_emitted)
            .unwrap_or_else(clock::now_iso);
        tx.execute(
            "UPDATE sessions SET last_sequence = ?1, updated_at = CASE WHEN updated_at < ?2 THEN ?2 ELSE updated_at END WHERE id = ?3",
            params![new_last, updated_at, session_id],
        )?;
    }

    if let Some(patch) = session_patch {
        apply_session_patch_in_tx(&tx, session_id, patch)?;
    }

    tx.commit()?;
    Ok(new_last)
}

fn db_computer(
    conn: &mut Connection,
    scope: &str,
    session: &str,
    edit: ComputerEdit,
) -> Result<Vec<ChatComputer>, WriteError> {
    let behavior = match &edit {
        ComputerEdit::Read => TransactionBehavior::Deferred,
        ComputerEdit::Replace(_) => TransactionBehavior::Immediate,
    };
    let tx = conn.transaction_with_behavior(behavior)?;
    let raw: Option<String> = tx
        .query_row(
            "SELECT selection FROM chat_computers WHERE scope = ?1 AND session_id = ?2",
            params![scope, session],
            |r| r.get(0),
        )
        .optional()?;
    // Read pre-collection records, including old text-only mentions. An
    // empty scope stays inert until the user explicitly selects a new one.
    let current = match raw {
        Some(json) => serde_json::from_str::<Vec<ChatComputer>>(&json)
            .or_else(|_| serde_json::from_str::<ChatComputer>(&json).map(|one| vec![one]))
            .ok()
            .filter(|list| ChatComputer::valid_set(list))
            .ok_or_else(|| WriteError::Logic("Invalid saved computers.".into()))?,
        None => vec![],
    };
    let ComputerEdit::Replace(update) = edit else {
        return Ok(current);
    };
    if current != update.expected
        || !ChatComputer::valid_set(&update.next)
        || update
            .next
            .iter()
            .any(|c| c.commands.is_empty() && !current.contains(c))
    {
        return Err(WriteError::Logic(
            "The selected computers have changed.".into(),
        ));
    }
    let next = update.next;
    if next.is_empty() {
        tx.execute(
            "DELETE FROM chat_computers WHERE scope = ?1 AND session_id = ?2",
            params![scope, session],
        )?;
    } else {
        let json = match next.as_slice() {
            [one] => serde_json::to_string(one),
            _ => serde_json::to_string(&next),
        }
        .map_err(|e| WriteError::Logic(e.to_string()))?;
        tx.execute(
            "INSERT INTO chat_computers(scope, session_id, selection) VALUES (?1, ?2, ?3)
             ON CONFLICT(scope, session_id) DO UPDATE SET selection = excluded.selection",
            params![scope, session, json],
        )?;
    }
    tx.commit()?;
    Ok(next)
}

fn db_purge_session(conn: &mut Connection, session_id: &str) -> Result<(), WriteError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM sessions WHERE id = ?1", [session_id])?;
    tx.commit()?;
    Ok(())
}

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSessionRecord> {
    Ok(ChatSessionRecord {
        id: row.get(0)?,
        workspace_root: row.get(1)?,
        provider_id: row.get(2)?,
        provider_session_id: row.get(3)?,
        title: row.get(4)?,
        title_source: row.get(5)?,
        model: row.get(6)?,
        selection: selection_value(&row.get::<_, String>(7)?),
        sandboxed: row.get(8)?,
        source_scope_id: row.get(9)?,
        last_state: row.get(10)?,
        last_sequence: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        archived_at: row.get(14)?,
        deleted_at: row.get(15)?,
    })
}

const SESSION_COLUMNS: &str = "id, workspace_root, provider_id, provider_session_id, title, title_source, model, selection, sandboxed, source_scope_id, last_state, last_sequence, created_at, updated_at, archived_at, deleted_at";

/// `selection` is always stored as a JSON object.
fn selection_text(selection: &Value) -> String {
    if selection.is_object() {
        selection.to_string()
    } else {
        "{}".into()
    }
}

/// An unreadable `selection` falls back to an empty object: routing then uses
/// defaults, which never loosens the sandbox or the history-source guard.
fn selection_value(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

fn db_get_session(
    conn: &Connection,
    session_id: &str,
    workspace_root: Option<&str>,
) -> AgentResult<Option<ChatSessionRecord>> {
    let found = match workspace_root.filter(|r| !r.is_empty()) {
        Some(root) => conn
            .query_row(
                &format!(
                    "SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1 AND workspace_root = ?2 AND deleted_at IS NULL"
                ),
                params![session_id, root],
                row_to_session,
            )
            .optional(),
        None => conn
            .query_row(
                &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1 AND deleted_at IS NULL"),
                params![session_id],
                row_to_session,
            )
            .optional(),
    }
    .map_err(|e| AgentError::new(format!("Failed to read chat session: {e}")))?;
    Ok(found)
}

fn db_load_session_with_events(
    conn: &Connection,
    session_id: &str,
    workspace_root: Option<&str>,
) -> AgentResult<Option<LoadedChatRecord>> {
    let Some(session) = db_get_session(conn, session_id, workspace_root)? else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT session_id, sequence, schema_version, kind, turn_id, item_id, emitted_at, envelope
             FROM events
             WHERE session_id = ?1
             ORDER BY sequence ASC",
        )
        .map_err(|e| AgentError::new(format!("Failed to prepare event query: {e}")))?;
    let rows = stmt
        .query_map([&session.id], |row| {
            let raw_json: String = row.get(7)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, String>(6)?,
                raw_json,
            ))
        })
        .map_err(|e| AgentError::new(format!("Failed to query chat events: {e}")))?;

    let mut events = Vec::new();
    for row in rows {
        let (sid, sequence, schema_version, kind, turn_id, item_id, emitted_at, raw_json) =
            row.map_err(|e| AgentError::new(format!("Failed to decode chat event row: {e}")))?;
        let envelope: Value = serde_json::from_str(&raw_json).map_err(|e| {
            AgentError::new(format!("Corrupt event JSON at ({sid}, {sequence}): {e}"))
        })?;
        events.push(ChatEventRecord {
            session_id: sid,
            sequence,
            schema_version,
            kind,
            turn_id,
            item_id,
            emitted_at,
            envelope,
        });
    }
    Ok(Some(LoadedChatRecord { session, events }))
}

fn db_list_sessions(
    conn: &Connection,
    query: &ListChatSessionsQuery,
) -> AgentResult<Vec<ChatSessionRecord>> {
    let mut sql = format!(
        "SELECT {SESSION_COLUMNS} FROM sessions WHERE ({} OR deleted_at IS NULL)",
        if query.include_deleted { 1 } else { 0 }
    );
    let mut owned_params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(root) = query.workspace_root.as_deref().filter(|r| !r.is_empty()) {
        owned_params.push(rusqlite::types::Value::Text(root.to_string()));
        sql.push_str(&format!(" AND workspace_root = ?{}", owned_params.len()));
    }
    if let Some(provider_id) = query.provider_id.as_deref().filter(|p| !p.is_empty()) {
        owned_params.push(rusqlite::types::Value::Text(provider_id.to_string()));
        sql.push_str(&format!(" AND provider_id = ?{}", owned_params.len()));
    }
    if !query.include_archived {
        sql.push_str(" AND archived_at IS NULL");
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC");
    if let Some(limit) = query.limit {
        owned_params.push(rusqlite::types::Value::Integer(limit as i64));
        sql.push_str(&format!(" LIMIT ?{}", owned_params.len()));
        if query.offset > 0 {
            owned_params.push(rusqlite::types::Value::Integer(query.offset as i64));
            sql.push_str(&format!(" OFFSET ?{}", owned_params.len()));
        }
    }
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AgentError::new(format!("Failed to prepare session list query: {e}")))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(owned_params), row_to_session)
        .map_err(|e| AgentError::new(format!("Failed to list chat sessions: {e}")))?;
    let mut sessions = Vec::new();
    for row in rows {
        sessions
            .push(row.map_err(|e| AgentError::new(format!("Failed to read session row: {e}")))?);
    }
    Ok(sessions)
}

fn db_find_by_provider_session(
    conn: &Connection,
    provider_id: &str,
    provider_session_id: &str,
) -> AgentResult<Option<ChatSessionRecord>> {
    conn.query_row(
        &format!(
            "SELECT {SESSION_COLUMNS} FROM sessions
             WHERE provider_id = ?1 AND provider_session_id = ?2 AND deleted_at IS NULL
             ORDER BY updated_at DESC
             LIMIT 1"
        ),
        params![provider_id, provider_session_id],
        row_to_session,
    )
    .optional()
    .map_err(|e| AgentError::new(format!("Failed to query provider binding: {e}")))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/po_agent/storage/chat_record_store.rs"]
mod integration_tests;
