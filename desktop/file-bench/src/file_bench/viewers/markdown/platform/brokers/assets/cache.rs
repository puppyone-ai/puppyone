//! Bounded LRU cache, cooperative cancellation, and revision tracking core
//! for `AssetBroker` (`platform/brokers/assets/cache.rs`, `TODO-33`, `TODO-91`).
use crate::file_bench::viewers::markdown::platform::policy::asset::{AssetFailure, ContentStamp};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Maximum decoded bitmap entries kept in `AssetBroker` (`TODO-91`).
pub const MAX_CACHE_ENTRIES: usize = 256;
/// Maximum total decoded bitmap bytes (`64 MiB`, `TODO-91`).
pub const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Cooperative cancellation token attached to each in-flight asset decode/fetch.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Composite cache key: `(workspace_id, canonical_path_or_url, content_stamp)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetKey {
    pub workspace_id: String,
    pub target: String,
    pub stamp: ContentStamp,
}

impl AssetKey {
    pub fn logical_id(&self) -> (&str, &str) {
        (&self.workspace_id, &self.target)
    }
}

/// Decoded asset state returned to Markdown widgets.
#[derive(Clone)]
pub enum AssetState<I = Arc<gpui::RenderImage>> {
    Loading,
    Ready { image: I, width: f32, height: f32 },
    Failed(AssetFailure),
}

struct Entry<I> {
    state: AssetState<I>,
    bytes: usize,
    used: u64,
    generation: u64,
    cancel: Option<CancelToken>,
}

/// Pure, deterministic LRU + cancellation + retry core of `AssetBroker`,
/// generic over bitmap handle `I` for fast unit testing (`TODO-33`, `TODO-91`).
pub struct BrokerCore<I> {
    entries: HashMap<AssetKey, Entry<I>>,
    revisions: HashMap<(String, String), u64>,
    clock: u64,
    next_generation: u64,
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
}

impl<I: Clone> Default for BrokerCore<I> {
    fn default() -> Self {
        Self::new(MAX_CACHE_ENTRIES, MAX_CACHE_BYTES)
    }
}

impl<I: Clone> BrokerCore<I> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            revisions: HashMap::new(),
            clock: 0,
            next_generation: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Current synthetic revision for hosted/non-disk workspace targets.
    pub fn revision(&self, workspace_id: &str, target: &str) -> u64 {
        self.revisions
            .get(&(workspace_id.to_owned(), target.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    /// Bumps the revision of `(workspace_id, target)` and evicts stale versions.
    pub fn bump_revision(&mut self, workspace_id: &str, target: &str) -> u64 {
        let pair = (workspace_id.to_owned(), target.to_owned());
        let next = self.revisions.get(&pair).copied().unwrap_or(0) + 1;
        self.revisions.insert(pair, next);
        self.purge_target(workspace_id, target, None);
        next
    }

    /// Looks up `key` (updating LRU recency) or starts a new cancellable load,
    /// returning `Err((generation, cancel_token))` only when the caller must
    /// spawn the background load (deduplicating concurrent `Loading` hits).
    pub fn get_or_begin(&mut self, key: AssetKey) -> Result<AssetState<I>, (u64, CancelToken)> {
        // Purge any older content-stamp entries for the same `(workspace_id, target)`.
        self.purge_target(&key.workspace_id, &key.target, Some(&key.stamp));
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            if !matches!(entry.state, AssetState::Loading) {
                entry.used = now;
            }
            return Ok(entry.state.clone());
        }
        self.next_generation += 1;
        let generation = self.next_generation;
        let token = CancelToken::new();
        self.entries.insert(
            key,
            Entry {
                state: AssetState::Loading,
                bytes: 0,
                used: u64::MAX,
                generation,
                cancel: Some(token.clone()),
            },
        );
        Err((generation, token))
    }

    /// Completes an in-flight load if `generation` is still current and uncancelled.
    pub fn settle(
        &mut self,
        key: AssetKey,
        generation: u64,
        result: Result<(I, f32, f32, usize), AssetFailure>,
    ) -> bool {
        let current = self.entries.get(&key);
        if current.is_none_or(|e| {
            e.generation != generation || e.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
        }) {
            return false;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        self.clock += 1;
        let used = self.clock;
        match result {
            Ok((image, width, height, bytes)) => {
                if bytes > self.max_bytes {
                    self.entries.insert(
                        key,
                        Entry {
                            state: AssetState::Failed(AssetFailure::ExceedsLimit {
                                limit_bytes: self.max_bytes as u64,
                            }),
                            bytes: 0,
                            used,
                            generation,
                            cancel: None,
                        },
                    );
                } else {
                    self.total_bytes += bytes;
                    self.entries.insert(
                        key,
                        Entry {
                            state: AssetState::Ready {
                                image,
                                width,
                                height,
                            },
                            bytes,
                            used,
                            generation,
                            cancel: None,
                        },
                    );
                }
            }
            Err(failure) => {
                self.entries.insert(
                    key,
                    Entry {
                        state: AssetState::Failed(failure),
                        bytes: 0,
                        used,
                        generation,
                        cancel: None,
                    },
                );
            }
        }
        self.evict_lru();
        true
    }

    /// Cancels an active or failed entry for `(workspace_id, target)` so the
    /// next render retries loading cleanly (`TODO-33`).
    pub fn retry(&mut self, workspace_id: &str, target: &str) {
        self.purge_target(workspace_id, target, None);
    }

    /// Cancels a specific `AssetKey` if currently loading or cached.
    pub fn cancel(&mut self, key: &AssetKey) {
        if let Some(removed) = self.entries.remove(key) {
            if let Some(cancel) = removed.cancel {
                cancel.cancel();
            }
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
    }

    fn purge_target(
        &mut self,
        workspace_id: &str,
        target: &str,
        keep_stamp: Option<&ContentStamp>,
    ) {
        let stale: Vec<AssetKey> = self
            .entries
            .keys()
            .filter(|k| {
                k.workspace_id == workspace_id
                    && k.target == target
                    && keep_stamp.is_none_or(|s| &k.stamp != s)
            })
            .cloned()
            .collect();
        for k in stale {
            self.cancel(&k);
        }
    }

    fn evict_lru(&mut self) {
        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(_, e)| !matches!(e.state, AssetState::Loading))
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/platform/brokers/assets/cache.rs"]
mod unit_tests;
