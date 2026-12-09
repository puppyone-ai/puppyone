//! Durable local session catalog and transcript store for Cloud **Personal BYO
//! Agent** conversations (`Codex`, `Claude Code`, `GitHub Copilot`).
//!
//! Mirrors the architecture shared by local `AgentConversationCatalog`
//! (`conversations.json`) and hosted `transcript_cache.rs`:
//! - Per-session atomic JSON snapshots under
//!   `<hub.dir>/byo-sessions/<blake3(storage\0session_id)>.json` carrying full
//!   transcript runs (`Vec<Run>`), selected model/effort, and native CLI
//!   `provider_sessions` thread IDs for multi-turn continuation on the user's
//!   persistent Personal Agent VM (`/home/node`).
//! - Lightweight per-storage metadata index
//!   `<hub.dir>/byo-sessions/<blake3(storage)>-index.json` (newest-first,
//!   bounded to [`MAX_CATALOG_SESSIONS`]) for instant History/sidebar recovery
//!   at `0ms` without waking any Cloud sandbox or Personal Agent VM.
//! - Bounded process-local LRU cache (`MAX_MEMORY_SESSIONS`) to avoid redundant
//!   disk I/O while keeping every write atomic (`0600` temp file + rename).
use super::cli::{
    cli_label, cloud_byo_agent_from_installation_id, cloud_byo_installation_id,
    default_cloud_byo_agent,
};
use crate::workspace::cloud::agent::Run;
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, PersonalAgentSessionRecordWire, PersonalAgentSessionSummaryWire, ReasoningEffort,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const RECORD_VERSION: u32 = 1;
const INDEX_VERSION: u32 = 1;
const MAX_MEMORY_SESSIONS: usize = 64;
const MAX_CATALOG_SESSIONS: usize = 500;

/// Stable prefix for Personal BYO Cloud conversation IDs.
pub const BYO_SESSION_PREFIX: &str = "byo-session-";

/// Returns whether `session_id` is a Personal BYO Cloud conversation ID.
pub fn is_byo_session_id(session_id: &str) -> bool {
    session_id.starts_with(BYO_SESSION_PREFIX)
}

/// Returns whether a persisted `RetainedItem::Chat` belongs to a Cloud
/// Personal BYO session (rather than Hosted `cloud-pi`).
pub fn is_byo_retained(runtime_id: Option<&str>, thread: Option<&str>) -> bool {
    runtime_id
        .and_then(cloud_byo_agent_from_installation_id)
        .is_some()
        || thread.is_some_and(is_byo_session_id)
}

/// Full persisted record for one Cloud Personal BYO conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ByoSessionRecord {
    #[serde(default = "default_record_version")]
    pub version: u32,
    pub session_id: String,
    pub project_id: String,
    pub cli: CliAgentId,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default = "default_next_seq")]
    pub next_seq: u64,
    /// Native CLI session/thread IDs inside `/home/node` on the Personal Agent
    /// VM (e.g. Codex `thread_id`, Claude `session_id`) for multi-turn resume.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub provider_sessions: HashMap<CliAgentId, String>,
    #[serde(default)]
    pub runs: Vec<Run>,
}

fn default_record_version() -> u32 {
    RECORD_VERSION
}

fn default_next_seq() -> u64 {
    1
}

impl ByoSessionRecord {
    /// Constructs a normalized fallback record when a sidebar card points to a
    /// BYO session whose on-disk snapshot is missing.
    pub fn fallback(
        session_id: String,
        project_id: String,
        cli: CliAgentId,
        title: Option<&str>,
    ) -> Self {
        let now = crate::clock::now_iso();
        let now_ms = crate::clock::now_ms();
        Self {
            version: RECORD_VERSION,
            session_id,
            project_id,
            cli,
            runtime_id: cloud_byo_installation_id(cli).to_owned(),
            model: None,
            reasoning_effort: None,
            title: title
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| cli_label(cli)),
            created_at: now.clone(),
            updated_at: now,
            updated_at_ms: now_ms,
            next_seq: 1,
            provider_sessions: HashMap::new(),
            runs: Vec::new(),
        }
    }

    /// Normalizes a cold-loaded record so any turn that was mid-flight when
    /// the app exited is never left permanently stuck in `"running"`.
    pub fn into_restored(mut self) -> Self {
        if self.runtime_id.trim().is_empty() {
            self.runtime_id = cloud_byo_installation_id(self.cli).to_owned();
        }
        let mut max_seq = 0u64;
        for run in &mut self.runs {
            max_seq = max_seq.max(run.sequence);
            if run.state == "running" {
                run.state = "stopped".to_owned();
                run.stop_requested = false;
                if let Some(tools) = &mut run.tools {
                    for tool in tools.iter_mut() {
                        if tool.state == "executing" || tool.state == "waiting" {
                            tool.state = "completed".to_owned();
                        }
                    }
                }
            }
        }
        self.next_seq = self
            .next_seq
            .max(max_seq.saturating_add(1))
            .max((self.runs.len() as u64).saturating_add(1));
        self
    }

    /// Derives the lightweight metadata-only catalog summary for this record.
    pub fn summary(&self) -> ByoSessionSummary {
        let runtime_id = if self.runtime_id.trim().is_empty() {
            cloud_byo_installation_id(self.cli).to_owned()
        } else {
            self.runtime_id.clone()
        };
        let terminal_state = self
            .runs
            .last()
            .map(|r| match r.state.as_str() {
                "succeeded" => "completed",
                "stopped" => "interrupted",
                "failed" => "failed",
                "running" => "running",
                _ => "idle",
            })
            .unwrap_or("idle")
            .to_owned();
        ByoSessionSummary {
            session_id: self.session_id.clone(),
            project_id: self.project_id.clone(),
            cli: self.cli,
            runtime_id,
            title: self.title.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            updated_at_ms: self.updated_at_ms,
            provider_session_id: self.provider_sessions.get(&self.cli).cloned(),
            terminal_state,
        }
    }

    /// Serializes this record into the extensible cloud sync wire contract
    /// (`PUT /projects/{project_id}/agent-compute/sessions/{session_id}`).
    pub fn to_wire(&self) -> PersonalAgentSessionRecordWire {
        let summary = self.summary();
        PersonalAgentSessionRecordWire {
            version: self.version.max(1),
            session_id: self.session_id.clone(),
            project_id: self.project_id.clone(),
            cli: self.cli.as_str().to_owned(),
            runtime_id: summary.runtime_id,
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort.map(|e| e.as_str().to_owned()),
            title: self.title.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            updated_at_ms: self.updated_at_ms,
            next_seq: self.next_seq.max(1),
            provider_sessions: self
                .provider_sessions
                .iter()
                .map(|(cli, sid)| (cli.as_str().to_owned(), sid.clone()))
                .collect(),
            runs: self.runs.clone(),
            terminal_state: Some(summary.terminal_state),
            metadata: serde_json::Map::new(),
        }
    }

    /// Hydrates a local [`ByoSessionRecord`] from a cloud-synced wire payload.
    /// Returns `None` if the session uses an unknown future CLI slug or empty ID.
    pub fn from_wire(wire: PersonalAgentSessionRecordWire) -> Option<Self> {
        if wire.session_id.trim().is_empty() {
            return None;
        }
        let cli = CliAgentId::parse(&wire.cli)
            .or_else(|| cloud_byo_agent_from_installation_id(&wire.runtime_id))?;
        let runtime_id = if wire.runtime_id.trim().is_empty() {
            cloud_byo_installation_id(cli).to_owned()
        } else {
            wire.runtime_id
        };
        let provider_sessions: HashMap<CliAgentId, String> = wire
            .provider_sessions
            .into_iter()
            .filter_map(|(k, v)| {
                let id = CliAgentId::parse(&k)?;
                let trimmed = v.trim();
                (!trimmed.is_empty()).then(|| (id, trimmed.to_owned()))
            })
            .collect();
        let now_iso = crate::clock::now_iso();
        let updated_at = if wire.updated_at.trim().is_empty() {
            now_iso.clone()
        } else {
            wire.updated_at
        };
        let created_at = if wire.created_at.trim().is_empty() {
            updated_at.clone()
        } else {
            wire.created_at
        };
        Some(
            Self {
                version: wire.version.max(1),
                session_id: wire.session_id,
                project_id: wire.project_id,
                cli,
                runtime_id,
                model: wire.model.filter(|m| !m.trim().is_empty()),
                reasoning_effort: wire
                    .reasoning_effort
                    .as_deref()
                    .and_then(ReasoningEffort::parse),
                title: wire.title,
                created_at,
                updated_at,
                updated_at_ms: wire.updated_at_ms,
                next_seq: wire.next_seq.max(1),
                provider_sessions,
                runs: wire.runs,
            }
            .into_restored(),
        )
    }
}

/// Lightweight metadata-only catalog entry stored in the per-storage index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByoSessionSummary {
    pub session_id: String,
    pub project_id: String,
    pub cli: CliAgentId,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub terminal_state: String,
}

impl ByoSessionSummary {
    /// Converts a cloud-synced summary row into a local [`ByoSessionSummary`].
    /// Unknown future provider slugs return `None` cleanly.
    pub fn from_wire(wire: PersonalAgentSessionSummaryWire) -> Option<Self> {
        if wire.session_id.trim().is_empty() {
            return None;
        }
        let cli = CliAgentId::parse(&wire.cli)
            .or_else(|| cloud_byo_agent_from_installation_id(&wire.runtime_id))?;
        let runtime_id = if wire.runtime_id.trim().is_empty() {
            cloud_byo_installation_id(cli).to_owned()
        } else {
            wire.runtime_id
        };
        let title = if wire.title.trim().is_empty() {
            cli_label(cli).to_owned()
        } else {
            wire.title
        };
        Some(Self {
            session_id: wire.session_id,
            project_id: wire.project_id,
            cli,
            runtime_id,
            title,
            created_at: wire.created_at,
            updated_at: wire.updated_at,
            updated_at_ms: wire.updated_at_ms,
            provider_session_id: wire.provider_session_id.filter(|s| !s.trim().is_empty()),
            terminal_state: wire.terminal_state.unwrap_or_else(|| "idle".into()),
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ByoSessionIndex {
    #[serde(default = "default_index_version")]
    version: u32,
    #[serde(default)]
    sessions: Vec<ByoSessionSummary>,
}

fn default_index_version() -> u32 {
    INDEX_VERSION
}

#[derive(Default)]
struct MemoryCache {
    records: HashMap<String, ByoSessionRecord>,
    mru: VecDeque<String>,
}

impl MemoryCache {
    fn get(&mut self, key: &str) -> Option<ByoSessionRecord> {
        let record = self.records.get(key)?.clone();
        self.touch(key);
        Some(record)
    }

    fn put(&mut self, key: String, record: ByoSessionRecord) -> bool {
        if self
            .records
            .get(&key)
            .is_some_and(|existing| *existing == record)
        {
            self.touch(&key);
            return false;
        }
        self.records.insert(key.clone(), record);
        self.touch(&key);
        while self.mru.len() > MAX_MEMORY_SESSIONS {
            if let Some(oldest) = self.mru.pop_back() {
                self.records.remove(&oldest);
            }
        }
        true
    }

    fn remove(&mut self, key: &str) {
        self.records.remove(key);
        self.mru.retain(|k| k != key);
    }

    fn clear(&mut self) {
        self.records.clear();
        self.mru.clear();
    }

    fn touch(&mut self, key: &str) {
        self.mru.retain(|k| k != key);
        self.mru.push_front(key.to_owned());
    }
}

fn cache() -> &'static Mutex<MemoryCache> {
    static CACHE: OnceLock<Mutex<MemoryCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(MemoryCache::default()))
}

fn index_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn next_temp_nonce() -> u64 {
    static NONCE: AtomicU64 = AtomicU64::new(1);
    NONCE.fetch_add(1, Ordering::Relaxed)
}

fn store_dir(dir: &Path) -> PathBuf {
    dir.join("byo-sessions")
}

fn disk_key(storage: &str, session_id: &str) -> String {
    blake3::hash(format!("{storage}\u{0}{session_id}").as_bytes())
        .to_hex()
        .to_string()
}

fn memory_key(dir: &Path, storage: &str, session_id: &str) -> String {
    blake3::hash(format!("{}\u{0}{storage}\u{0}{session_id}", dir.to_string_lossy()).as_bytes())
        .to_hex()
        .to_string()
}

fn record_path(dir: &Path, storage: &str, session_id: &str) -> PathBuf {
    store_dir(dir).join(format!("{}.json", disk_key(storage, session_id)))
}

fn index_path(dir: &Path, storage: &str) -> PathBuf {
    let key = blake3::hash(storage.as_bytes()).to_hex().to_string();
    store_dir(dir).join(format!("{key}-index.json"))
}

fn write_atomic_private<T: Serialize>(path: &Path, value: &T) {
    let Ok(bytes) = serde_json::to_vec(value) else {
        return;
    };
    if let Some(parent) = path.parent()
        && crate::platform::fs::create_private_dir_all(parent).is_err()
    {
        return;
    }
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), next_temp_nonce()));
    let written = crate::platform::fs::open_private_truncate(&tmp)
        .and_then(|mut file| file.write_all(&bytes));
    if written.is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn read_index(dir: &Path, storage: &str) -> ByoSessionIndex {
    let path = index_path(dir, storage);
    let Ok(bytes) = std::fs::read(&path) else {
        return ByoSessionIndex {
            version: INDEX_VERSION,
            sessions: Vec::new(),
        };
    };
    serde_json::from_slice::<ByoSessionIndex>(&bytes).unwrap_or(ByoSessionIndex {
        version: INDEX_VERSION,
        sessions: Vec::new(),
    })
}

/// Loads one persisted Personal BYO session synchronously (`0ms` via LRU or
/// single-file read). Returns `None` on miss or unreadable/corrupt JSON.
pub fn load(dir: &Path, storage: &str, session_id: &str) -> Option<ByoSessionRecord> {
    if session_id.trim().is_empty() {
        return None;
    }
    let mem_key = memory_key(dir, storage, session_id);
    if let Ok(mut guard) = cache().lock()
        && let Some(hit) = guard.get(&mem_key)
    {
        return Some(hit.into_restored());
    }
    let path = record_path(dir, storage, session_id);
    let bytes = std::fs::read(&path).ok()?;
    let record = serde_json::from_slice::<ByoSessionRecord>(&bytes).ok()?;
    if record.session_id.trim().is_empty() {
        return None;
    }
    let restored = record.into_restored();
    if let Ok(mut guard) = cache().lock() {
        guard.put(mem_key, restored.clone());
    }
    Some(restored)
}

/// Persists `record` atomically to disk and updates the per-storage catalog
/// index. Never blocks or fails chat on disk error.
pub fn save(dir: &Path, storage: &str, record: &ByoSessionRecord) {
    if record.session_id.trim().is_empty() || storage.trim().is_empty() {
        return;
    }
    let mem_key = memory_key(dir, storage, &record.session_id);
    let unchanged = cache()
        .lock()
        .ok()
        .is_some_and(|guard| guard.records.get(&mem_key) == Some(record));
    if unchanged {
        return;
    }
    let path = record_path(dir, storage, &record.session_id);
    write_atomic_private(&path, record);
    if let Ok(mut guard) = cache().lock() {
        guard.put(mem_key, record.clone());
    }

    let summary = record.summary();
    let _guard = index_lock().lock();
    let mut index = read_index(dir, storage);
    index.version = INDEX_VERSION;
    index
        .sessions
        .retain(|entry| entry.session_id != summary.session_id);
    index.sessions.push(summary);
    index
        .sessions
        .sort_by_key(|b| std::cmp::Reverse(b.updated_at_ms));
    let evicted: Vec<String> = if index.sessions.len() > MAX_CATALOG_SESSIONS {
        index
            .sessions
            .drain(MAX_CATALOG_SESSIONS..)
            .map(|s| s.session_id)
            .collect()
    } else {
        Vec::new()
    };
    write_atomic_private(&index_path(dir, storage), &index);
    for stale_id in evicted {
        let _ = std::fs::remove_file(record_path(dir, storage, &stale_id));
        if let Ok(mut guard) = cache().lock() {
            guard.remove(&memory_key(dir, storage, &stale_id));
        }
    }
}

/// Lists all persisted Personal BYO session summaries for `(dir, storage)`,
/// newest activity first (`0ms` metadata-only read, never loads transcripts).
pub fn list(dir: &Path, storage: &str) -> Vec<ByoSessionSummary> {
    if storage.trim().is_empty() {
        return Vec::new();
    }
    let _guard = index_lock().lock();
    let mut index = read_index(dir, storage);
    index
        .sessions
        .sort_by_key(|b| std::cmp::Reverse(b.updated_at_ms));
    index.sessions
}

/// Looks up one catalog summary by `session_id` without loading transcripts.
pub fn summary_for(dir: &Path, storage: &str, session_id: &str) -> Option<ByoSessionSummary> {
    if session_id.trim().is_empty() || storage.trim().is_empty() {
        return None;
    }
    let _guard = index_lock().lock();
    read_index(dir, storage)
        .sessions
        .into_iter()
        .find(|s| s.session_id == session_id)
}

/// Resolves the [`ByoSessionRecord`] to reopen for `(dir, storage, project_id, session_id)`
/// and whether the port still needs a lazy cloud hydration (`true` when no local transcript
/// snapshot is present yet):
/// 1. Local on-disk/LRU snapshot (`load`) -> `(local, false)`.
/// 2. Metadata index summary (`summary_for`) -> skeleton record carrying the summary's
///    runtime, timestamps, and native `provider_session_id` -> `(record, true)`.
/// 3. Neither -> fresh fallback record using `fallback_cli` (or [`default_cloud_byo_agent`])
///    and `fallback_title` -> `(record, true)`.
pub fn restore_record(
    dir: &Path,
    storage: &str,
    project_id: &str,
    session_id: &str,
    fallback_cli: Option<CliAgentId>,
    fallback_title: Option<&str>,
) -> (ByoSessionRecord, bool) {
    if let Some(local) = load(dir, storage, session_id) {
        return (local, false);
    }
    if let Some(summary) = summary_for(dir, storage, session_id) {
        let mut rec = ByoSessionRecord::fallback(
            summary.session_id,
            project_id.to_owned(),
            summary.cli,
            Some(&summary.title),
        );
        rec.runtime_id = summary.runtime_id;
        if !summary.created_at.trim().is_empty() {
            rec.created_at = summary.created_at;
        }
        if !summary.updated_at.trim().is_empty() {
            rec.updated_at = summary.updated_at;
        }
        rec.updated_at_ms = summary.updated_at_ms;
        if let Some(psid) = summary.provider_session_id {
            rec.provider_sessions.insert(summary.cli, psid);
        }
        return (rec, true);
    }
    (
        ByoSessionRecord::fallback(
            session_id.to_owned(),
            project_id.to_owned(),
            fallback_cli.unwrap_or_else(default_cloud_byo_agent),
            fallback_title,
        ),
        true,
    )
}

/// Reconciles cloud-synced Personal BYO session summaries and soft-delete
/// tombstones into the local per-storage index without waking any VM:
/// - Evicts sessions named in `deleted_ids` from memory, disk, and index.
/// - Inserts sessions discovered on another device into the index (leaving
///   their local transcript file absent so opening them lazily hydrates runs).
/// - When cloud has a strictly newer `updated_at_ms` than the local copy,
///   updates index metadata and invalidates the stale local snapshot so the
///   next open hydrates the newest turns from cloud.
///
/// Returns `true` when the local index changed.
pub fn merge_remote_summaries(
    dir: &Path,
    storage: &str,
    remote_summaries: &[ByoSessionSummary],
    deleted_ids: &[String],
) -> bool {
    if storage.trim().is_empty() {
        return false;
    }
    let deleted: HashSet<&str> = deleted_ids
        .iter()
        .map(String::as_str)
        .filter(|id| !id.trim().is_empty())
        .collect();
    let mut stale_snapshots: Vec<String> = Vec::new();
    let mut changed = false;

    {
        let _guard = index_lock().lock();
        let mut index = read_index(dir, storage);
        index.version = INDEX_VERSION;

        if !deleted.is_empty() {
            let before = index.sessions.len();
            index
                .sessions
                .retain(|s| !deleted.contains(s.session_id.as_str()));
            if index.sessions.len() != before {
                changed = true;
            }
            for sid in &deleted {
                stale_snapshots.push((*sid).to_owned());
            }
        }

        for remote in remote_summaries {
            if remote.session_id.trim().is_empty() || deleted.contains(remote.session_id.as_str()) {
                continue;
            }
            if let Some(local) = index
                .sessions
                .iter_mut()
                .find(|s| s.session_id == remote.session_id)
            {
                if remote.updated_at_ms > local.updated_at_ms {
                    *local = remote.clone();
                    stale_snapshots.push(remote.session_id.clone());
                    changed = true;
                }
            } else {
                index.sessions.push(remote.clone());
                changed = true;
            }
        }

        if changed {
            index
                .sessions
                .sort_by_key(|b| std::cmp::Reverse(b.updated_at_ms));
            if index.sessions.len() > MAX_CATALOG_SESSIONS {
                for evicted in index.sessions.drain(MAX_CATALOG_SESSIONS..) {
                    stale_snapshots.push(evicted.session_id);
                }
            }
            write_atomic_private(&index_path(dir, storage), &index);
        }
    }

    for sid in stale_snapshots {
        if let Ok(mut guard) = cache().lock() {
            guard.remove(&memory_key(dir, storage, &sid));
        }
        let _ = std::fs::remove_file(record_path(dir, storage, &sid));
    }

    changed
}

/// Removes one persisted Personal BYO session snapshot and its index entry.
pub fn remove(dir: &Path, storage: &str, session_id: &str) {
    if session_id.trim().is_empty() || storage.trim().is_empty() {
        return;
    }
    if let Ok(mut guard) = cache().lock() {
        guard.remove(&memory_key(dir, storage, session_id));
    }
    let _ = std::fs::remove_file(record_path(dir, storage, session_id));
    let _guard = index_lock().lock();
    let mut index = read_index(dir, storage);
    let before = index.sessions.len();
    index.sessions.retain(|s| s.session_id != session_id);
    if index.sessions.len() != before {
        write_atomic_private(&index_path(dir, storage), &index);
    }
}

/// Removes every persisted Personal BYO session snapshot and the index file
/// belonging to a deleted Cloud Computer's `storage` namespace.
pub fn remove_storage(dir: &Path, storage: &str) {
    if storage.trim().is_empty() {
        return;
    }
    let _guard = index_lock().lock();
    let index = read_index(dir, storage);
    for entry in &index.sessions {
        if let Ok(mut guard) = cache().lock() {
            guard.remove(&memory_key(dir, storage, &entry.session_id));
        }
        let _ = std::fs::remove_file(record_path(dir, storage, &entry.session_id));
    }
    let _ = std::fs::remove_file(index_path(dir, storage));
}

/// Clears the process-local in-memory LRU cache (called on sign-out / account switch).
pub fn clear_memory() {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::workspace::cloud::agent::{RunSnapshot, Tool, ToolResult};
    use core::prelude::v1::test;

    fn sample_run(
        id: &str,
        session_id: &str,
        state: &str,
        seq: u64,
        prompt: &str,
        text: &str,
    ) -> Run {
        Run {
            id: id.into(),
            project_id: "proj-bondi".into(),
            workbench_id: None,
            agent_id: "codex".into(),
            session_id: session_id.into(),
            user_id: Some("user-1".into()),
            sender_name: None,
            sender_avatar_url: None,
            session_visibility: None,
            session_owner_user_id: None,
            session_owner_name: None,
            request_id: id.into(),
            prompt: prompt.into(),
            state: state.into(),
            sequence: seq,
            stop_requested: false,
            snapshot: RunSnapshot {
                text: Some(text.into()),
                code: None,
            },
            publication: None,
            tools: Some(vec![Tool {
                call_id: "call-1".into(),
                name: "bash".into(),
                input: serde_json::json!({"command": "uname -a"}),
                state: if state == "running" {
                    "executing".into()
                } else {
                    "completed".into()
                },
                result: Some(ToolResult {
                    content: vec![serde_json::json!({"type": "text", "text": "Linux x86_64"})],
                    is_error: false,
                    details: None,
                }),
            }]),
            created_at: "2026-12-07T01:00:00Z".into(),
            updated_at: "2026-12-07T01:00:05Z".into(),
        }
    }

    fn sample_record(session_id: &str, updated_at_ms: i64, state: &str) -> ByoSessionRecord {
        let mut provider_sessions = HashMap::new();
        provider_sessions.insert(CliAgentId::Codex, "codex-thread-xyz".to_owned());
        ByoSessionRecord {
            version: RECORD_VERSION,
            session_id: session_id.to_owned(),
            project_id: "proj-bondi".to_owned(),
            cli: CliAgentId::Codex,
            runtime_id: "cloud-byo-codex".to_owned(),
            model: Some("gpt-5.4".to_owned()),
            reasoning_effort: Some(ReasoningEffort::High),
            title: "你能操纵电脑吗?".to_owned(),
            created_at: "2026-12-07T01:00:00Z".to_owned(),
            updated_at: "2026-12-07T01:00:05Z".to_owned(),
            updated_at_ms,
            next_seq: 2,
            provider_sessions,
            runs: vec![sample_run(
                "byo-run-1",
                session_id,
                state,
                1,
                "你能操纵电脑吗?",
                "我可以操作终端并检查 Linux 环境。",
            )],
        }
    }

    #[test]
    fn roundtrip_survives_cold_restart_and_preserves_provider_session_and_tools() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
        let record = sample_record("byo-session-001", 1_765_000_000_000, "succeeded");
        save(dir.path(), storage, &record);

        // Simulate cold restart by clearing the process-local LRU cache.
        clear_memory();
        let loaded = load(dir.path(), storage, "byo-session-001").expect("loaded from disk");
        assert_eq!(loaded.session_id, "byo-session-001");
        assert_eq!(loaded.cli, CliAgentId::Codex);
        assert_eq!(loaded.runtime_id, "cloud-byo-codex");
        assert_eq!(loaded.model.as_deref(), Some("gpt-5.4"));
        assert_eq!(loaded.reasoning_effort, Some(ReasoningEffort::High));
        assert_eq!(
            loaded
                .provider_sessions
                .get(&CliAgentId::Codex)
                .map(String::as_str),
            Some("codex-thread-xyz")
        );
        assert_eq!(loaded.runs.len(), 1);
        assert_eq!(loaded.runs[0].prompt, "你能操纵电脑吗?");
        assert_eq!(
            loaded.runs[0].snapshot.text.as_deref(),
            Some("我可以操作终端并检查 Linux 环境。")
        );
        assert_eq!(loaded.runs[0].tools.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn cold_load_normalizes_interrupted_in_flight_run_to_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
        let record = sample_record("byo-session-inflight", 1_765_000_000_000, "running");
        save(dir.path(), storage, &record);
        clear_memory();

        let restored = load(dir.path(), storage, "byo-session-inflight").expect("restored");
        assert_eq!(restored.runs[0].state, "stopped");
        assert!(!restored.runs[0].stop_requested);
        assert_eq!(
            restored.runs[0].tools.as_ref().unwrap()[0].state,
            "completed"
        );
        assert_eq!(restored.next_seq, 2);
    }

    #[test]
    fn index_lists_newest_first_and_remove_cleans_snapshot_and_index() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
        save(
            dir.path(),
            storage,
            &sample_record("byo-session-older", 1_765_000_000_000, "succeeded"),
        );
        save(
            dir.path(),
            storage,
            &sample_record("byo-session-newer", 1_765_000_100_000, "succeeded"),
        );

        let listed = list(dir.path(), storage);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].session_id, "byo-session-newer");
        assert_eq!(listed[1].session_id, "byo-session-older");

        remove(dir.path(), storage, "byo-session-newer");
        clear_memory();
        assert!(load(dir.path(), storage, "byo-session-newer").is_none());
        let after_remove = list(dir.path(), storage);
        assert_eq!(after_remove.len(), 1);
        assert_eq!(after_remove[0].session_id, "byo-session-older");

        remove_storage(dir.path(), storage);
        clear_memory();
        assert!(load(dir.path(), storage, "byo-session-older").is_none());
        assert!(list(dir.path(), storage).is_empty());
    }

    #[test]
    fn corrupt_files_are_ignored_safely() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
        let path = record_path(dir.path(), storage, "byo-session-corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{not valid json").unwrap();
        assert!(load(dir.path(), storage, "byo-session-corrupt").is_none());
    }

    #[test]
    fn classifies_byo_retained_items_and_session_ids() {
        assert!(is_byo_session_id("byo-session-123"));
        assert!(!is_byo_session_id("hosted-session-123"));
        assert!(is_byo_retained(Some("cloud-byo-codex"), Some("anything")));
        assert!(is_byo_retained(Some("cloud-pi"), Some("byo-session-123")));
        assert!(!is_byo_retained(Some("cloud-pi"), Some("hosted-123")));
        assert!(!is_byo_retained(None, None));
    }

    #[test]
    fn merge_remote_summaries_discovers_updates_and_respects_tombstones() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-sync/root/";
        let mut local = sample_record("byo-session-local", 1_000, "succeeded");
        local.title = "Old local title".into();
        save(dir.path(), storage, &local);
        save(
            dir.path(),
            storage,
            &sample_record("byo-session-deleted", 2_000, "succeeded"),
        );

        let remote_discovered = ByoSessionSummary {
            session_id: "byo-session-from-b".into(),
            project_id: "proj-sync".into(),
            cli: CliAgentId::Codex,
            runtime_id: "cloud-byo-codex".into(),
            title: "Created on Machine B".into(),
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:01:00Z".into(),
            updated_at_ms: 5_000,
            provider_session_id: Some("thread-b".into()),
            terminal_state: "completed".into(),
        };
        let remote_newer = ByoSessionSummary {
            session_id: "byo-session-local".into(),
            project_id: "proj-sync".into(),
            cli: CliAgentId::Codex,
            runtime_id: "cloud-byo-codex".into(),
            title: "Updated on Machine B".into(),
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:02:00Z".into(),
            updated_at_ms: 6_000,
            provider_session_id: Some("thread-a-v2".into()),
            terminal_state: "completed".into(),
        };

        let changed = merge_remote_summaries(
            dir.path(),
            storage,
            &[remote_discovered, remote_newer],
            &["byo-session-deleted".into()],
        );
        assert!(changed);

        let listed = list(dir.path(), storage);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].session_id, "byo-session-local");
        assert_eq!(listed[0].title, "Updated on Machine B");
        assert_eq!(listed[1].session_id, "byo-session-from-b");
        // Tombstoned session is gone from both index and disk.
        assert!(load(dir.path(), storage, "byo-session-deleted").is_none());
        // Stale local snapshot was evicted so next open lazily hydrates the newer turns.
        assert!(load(dir.path(), storage, "byo-session-local").is_none());
        // Discovered session has summary in index and no local snapshot until opened.
        assert!(load(dir.path(), storage, "byo-session-from-b").is_none());
        assert_eq!(
            summary_for(dir.path(), storage, "byo-session-from-b")
                .unwrap()
                .provider_session_id
                .as_deref(),
            Some("thread-b")
        );

        // Wire round-trip preserves full record and ignores unknown future CLI slugs safely.
        let wire = local.to_wire();
        let restored = ByoSessionRecord::from_wire(wire).expect("valid wire record");
        assert_eq!(restored.session_id, local.session_id);
        assert_eq!(restored.runs.len(), local.runs.len());
        let future_summary = PersonalAgentSessionSummaryWire {
            session_id: "byo-session-future".into(),
            project_id: "proj-sync".into(),
            cli: "future-cli-v9".into(),
            ..Default::default()
        };
        assert!(ByoSessionSummary::from_wire(future_summary).is_none());
    }

    #[test]
    fn restore_record_prefers_local_then_summary_then_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-restore/root/";

        // 1. Local on-disk snapshot exists -> returns local record with needs_cloud_hydrate = false.
        let local = sample_record("byo-session-local", 1_765_000_000_000, "succeeded");
        save(dir.path(), storage, &local);
        clear_memory();
        let (rec, needs_hydrate) = restore_record(
            dir.path(),
            storage,
            "proj-restore",
            "byo-session-local",
            Some(CliAgentId::Claude),
            Some("Ignored fallback title"),
        );
        assert!(!needs_hydrate);
        assert_eq!(rec.cli, CliAgentId::Codex);
        assert_eq!(rec.title, "你能操纵电脑吗?");
        assert_eq!(rec.runs.len(), 1);
        assert_eq!(
            rec.provider_sessions
                .get(&CliAgentId::Codex)
                .map(String::as_str),
            Some("codex-thread-xyz")
        );

        // 2. Only metadata summary exists (e.g. synced from another device) -> rebuilds from
        //    summary with needs_cloud_hydrate = true, preserving timestamps & provider_session_id.
        let summary = ByoSessionSummary {
            session_id: "byo-session-summary-only".into(),
            project_id: "proj-restore".into(),
            cli: CliAgentId::Claude,
            runtime_id: "cloud-byo-claude".into(),
            title: "From phone".into(),
            created_at: "2026-12-08T01:00:00Z".into(),
            updated_at: "2026-12-08T02:00:00Z".into(),
            updated_at_ms: 1_765_100_000_000,
            provider_session_id: Some("claude-sess-42".into()),
            terminal_state: "completed".into(),
        };
        assert!(merge_remote_summaries(dir.path(), storage, &[summary], &[]));
        let (rec, needs_hydrate) = restore_record(
            dir.path(),
            storage,
            "proj-restore",
            "byo-session-summary-only",
            Some(CliAgentId::Codex),
            Some("Ignored fallback title"),
        );
        assert!(needs_hydrate);
        assert_eq!(rec.session_id, "byo-session-summary-only");
        assert_eq!(rec.project_id, "proj-restore");
        assert_eq!(rec.cli, CliAgentId::Claude);
        assert_eq!(rec.runtime_id, "cloud-byo-claude");
        assert_eq!(rec.title, "From phone");
        assert_eq!(rec.created_at, "2026-12-08T01:00:00Z");
        assert_eq!(rec.updated_at, "2026-12-08T02:00:00Z");
        assert_eq!(rec.updated_at_ms, 1_765_100_000_000);
        assert_eq!(
            rec.provider_sessions
                .get(&CliAgentId::Claude)
                .map(String::as_str),
            Some("claude-sess-42")
        );
        assert!(rec.runs.is_empty());

        // 3. Neither local snapshot nor summary exists -> constructs empty fallback record
        //    with needs_cloud_hydrate = true (explicit CLI + title, and default CLI when None).
        let (rec, needs_hydrate) = restore_record(
            dir.path(),
            storage,
            "proj-restore",
            "byo-session-missing",
            Some(CliAgentId::Copilot),
            Some("Recovered chat"),
        );
        assert!(needs_hydrate);
        assert_eq!(rec.session_id, "byo-session-missing");
        assert_eq!(rec.project_id, "proj-restore");
        assert_eq!(rec.cli, CliAgentId::Copilot);
        assert_eq!(rec.title, "Recovered chat");
        assert!(rec.runs.is_empty());
        assert!(rec.provider_sessions.is_empty());

        let (default_rec, needs_hydrate_default) = restore_record(
            dir.path(),
            storage,
            "proj-restore",
            "byo-session-missing-default",
            None,
            None,
        );
        assert!(needs_hydrate_default);
        assert_eq!(default_rec.cli, default_cloud_byo_agent());
        assert!(default_rec.runs.is_empty());
    }
}
