//! Stale-While-Revalidate (SWR) transcript cache for hosted Cloud Agent
//! conversations (`src/app/ARCHITECTURE.md`).
//!
//! Keeps a bounded in-memory LRU (`MAX_MEMORY_SESSIONS`) backed by atomic JSON
//! snapshots under `<hub.dir>/transcripts/<blake3(storage\0session_id)>.json`
//! so reopening a sleeping or cold Cloud conversation paints its real messages
//! at `0ms` while `Core::load()` revalidates in the background.
use crate::workspace::cloud::agent::Run;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

const MAX_MEMORY_SESSIONS: usize = 64;

#[derive(Default)]
struct MemoryCache {
    entries: HashMap<String, Vec<Run>>,
    mru: VecDeque<String>,
}

impl MemoryCache {
    fn get(&mut self, key: &str) -> Option<Vec<Run>> {
        let runs = self.entries.get(key)?.clone();
        self.touch(key);
        Some(runs)
    }

    fn put(&mut self, key: String, runs: Vec<Run>) -> bool {
        if self
            .entries
            .get(&key)
            .is_some_and(|existing| *existing == runs)
        {
            self.touch(&key);
            return false;
        }
        self.entries.insert(key.clone(), runs);
        self.touch(&key);
        while self.mru.len() > MAX_MEMORY_SESSIONS {
            if let Some(oldest) = self.mru.pop_back() {
                self.entries.remove(&oldest);
            }
        }
        true
    }

    fn clear(&mut self) {
        self.entries.clear();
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

fn cache_path(dir: &Path, key: &str) -> PathBuf {
    dir.join("transcripts").join(format!("{key}.json"))
}

/// Loads the last known `Vec<Run>` for `(dir, storage, session_id)` synchronously
/// (in-memory LRU first, then atomic on-disk snapshot). Returns empty on miss
/// or unreadable/corrupt cache files.
pub(crate) fn load(dir: &Path, storage: &str, session_id: &str) -> Vec<Run> {
    let mem_key = memory_key(dir, storage, session_id);
    if let Ok(mut guard) = cache().lock()
        && let Some(hit) = guard.get(&mem_key)
    {
        return hit;
    }
    let path = cache_path(dir, &disk_key(storage, session_id));
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(runs) = serde_json::from_slice::<Vec<Run>>(&bytes) else {
        return Vec::new();
    };
    if !runs.is_empty()
        && let Ok(mut guard) = cache().lock()
    {
        guard.put(mem_key, runs.clone());
    }
    runs
}

/// Persists `runs` for `(dir, storage, session_id)` to the in-memory LRU and
/// atomically to disk when changed. Never blocks or fails chat on disk error.
pub(crate) fn store(dir: &Path, storage: &str, session_id: &str, runs: &[Run]) {
    if runs.is_empty() || session_id.trim().is_empty() {
        return;
    }
    let mem_key = memory_key(dir, storage, session_id);
    let changed = cache()
        .lock()
        .map(|mut guard| guard.put(mem_key, runs.to_vec()))
        .unwrap_or(true);
    if !changed {
        return;
    }
    let path = cache_path(dir, &disk_key(storage, session_id));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(runs) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Clears all in-memory cached transcripts (called on sign-out / account change).
pub(crate) fn clear_memory() {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::workspace::cloud::agent::RunSnapshot;
    use core::prelude::v1::test;

    fn sample_run(id: &str, session_id: &str, prompt: &str, text: &str) -> Run {
        Run {
            id: id.into(),
            project_id: "proj-1".into(),
            workbench_id: Some("wb-1".into()),
            agent_id: "agent-1".into(),
            session_id: session_id.into(),
            user_id: None,
            sender_name: None,
            sender_avatar_url: None,
            session_visibility: None,
            session_owner_user_id: None,
            session_owner_name: None,
            request_id: format!("req-{id}"),
            prompt: prompt.into(),
            state: "completed".into(),
            sequence: 1,
            stop_requested: false,
            snapshot: RunSnapshot {
                text: Some(text.into()),
                code: None,
            },
            publication: None,
            tools: Some(Vec::new()),
            created_at: "2026-12-04T00:00:00Z".into(),
            updated_at: "2026-12-04T00:00:01Z".into(),
        }
    }

    #[test]
    fn stores_and_hydrates_from_memory_and_disk_and_survives_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let storage = format!("test-storage-{}", uuid::Uuid::new_v4());
        let runs = vec![sample_run("r1", "s1", "hello", "world")];
        store(dir.path(), &storage, "s1", &runs);
        // Memory hit.
        assert_eq!(load(dir.path(), &storage, "s1"), runs);
        // Disk fallback after memory clear.
        clear_memory();
        assert_eq!(load(dir.path(), &storage, "s1"), runs);

        // Separate Hub directories never bleed into each other in memory.
        let other_dir = tempfile::tempdir().unwrap();
        assert!(load(other_dir.path(), &storage, "s1").is_empty());

        // Corrupt file degrades gracefully to empty.
        let bad_key = disk_key(&storage, "s-corrupt");
        let bad_path = cache_path(dir.path(), &bad_key);
        std::fs::create_dir_all(bad_path.parent().unwrap()).unwrap();
        std::fs::write(&bad_path, b"{not json").unwrap();
        assert!(load(dir.path(), &storage, "s-corrupt").is_empty());
    }
}
