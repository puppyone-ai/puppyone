//! `RenderBroker` (`TA-42`, `TA-50`, `TODO-34`):
//! platform port over `crate::render_service` providing:
//! - in-flight request deduplication by cache key;
//! - slot-based cancellation/skipping of superseded stale requests;
//! - retryable `Unavailable` & `Failed` states (`Unavailable` never permanently cached);
//! - bounded LRU `LAST_GOOD` cache replacing unbounded per-feature `thread_local!` maps.
pub use crate::render_service::{
    Kind, MAX_SOURCE_BYTES, MermaidTheme, RenderSlot, Rendered, Request, State, cache_key, hex,
    mermaid_config,
};

use gpui::{App, EntityId, Window};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
};

/// Maximum entries in the bounded `LAST_GOOD` diagram cache (`TODO-34`).
pub const MAX_LAST_GOOD_ENTRIES: usize = 64;
/// Maximum decoded bitmap bytes in `LAST_GOOD` (`32 MiB`, `TODO-34`).
pub const MAX_LAST_GOOD_BYTES: usize = 32 * 1024 * 1024;

/// Bounded LRU cache for last-good diagram bitmaps (`(EntityId, block_offset)`),
/// keeping previous good frames visible while edits re-render without unbounded growth.
pub struct LastGoodCache<R = Rendered> {
    entries: HashMap<(u64, usize), (R, usize, u64)>,
    clock: u64,
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
}

impl<R: Clone> Default for LastGoodCache<R> {
    fn default() -> Self {
        Self::new(MAX_LAST_GOOD_ENTRIES, MAX_LAST_GOOD_BYTES)
    }
}

impl<R: Clone> LastGoodCache<R> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
        }
    }

    pub fn get(&mut self, slot: (u64, usize)) -> Option<R> {
        self.clock += 1;
        let now = self.clock;
        let entry = self.entries.get_mut(&slot)?;
        entry.2 = now;
        Some(entry.0.clone())
    }

    pub fn insert(&mut self, slot: (u64, usize), rendered: R, bytes: usize) {
        if bytes > self.max_bytes {
            return;
        }
        if let Some((_, old_bytes, _)) = self.entries.remove(&slot) {
            self.total_bytes = self.total_bytes.saturating_sub(old_bytes);
        }
        self.clock += 1;
        let now = self.clock;
        self.total_bytes += bytes;
        self.entries.insert(slot, (rendered, bytes, now));
        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some((_, b, _)) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(b);
            }
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Deterministic queue/deduplication/cancellation coordinator (`TODO-34`).
/// Mirrors `render_service`'s invariants in a pure state machine so queue
/// deduplication, slot cancellation, and `Unavailable` retryability are
/// unit-tested without requiring a live native window.
pub struct RenderQueueCore<V> {
    settled: HashMap<u64, (Result<V, String>, u64)>,
    pending_keys: HashMap<u64, usize>,
    slots: HashMap<RenderSlot, u64>,
    queue: VecDeque<(u64, bool)>,
    busy: Option<u64>,
    clock: u64,
    max_entries: usize,
}

impl<V: Clone> RenderQueueCore<V> {
    pub fn new(max_entries: usize) -> Self {
        Self {
            settled: HashMap::new(),
            pending_keys: HashMap::new(),
            slots: HashMap::new(),
            queue: VecDeque::new(),
            busy: None,
            clock: 0,
            max_entries: max_entries.max(1),
        }
    }

    pub fn queued_len(&self) -> usize {
        self.queue
            .iter()
            .filter(|(_, cancelled)| !*cancelled)
            .count()
    }

    /// Submits `key` for `slot`:
    /// - returns cached `Ok(Ready)` / `Err(Failed)` on cache hit;
    /// - deduplicates concurrent requests sharing `key`;
    /// - cancels `slot`'s superseded queued request when `slot` moves to a new `key`.
    pub fn request(&mut self, slot: RenderSlot, key: u64) -> Option<Result<V, String>> {
        if let Some(prev) = self.slots.insert(slot, key)
            && prev != key
        {
            self.release_key_ref(prev);
        }
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.settled.get_mut(&key) {
            entry.1 = now;
            return Some(entry.0.clone());
        }
        let refs = self.pending_keys.entry(key).or_insert(0);
        *refs += 1;
        let already_enqueued =
            self.busy == Some(key) || self.queue.iter().any(|(k, c)| !*c && *k == key);
        if !already_enqueued {
            self.queue.push_back((key, false));
        }
        None
    }

    pub fn cancel_slot(&mut self, slot: RenderSlot) {
        if let Some(prev) = self.slots.remove(&slot) {
            self.release_key_ref(prev);
        }
    }

    fn release_key_ref(&mut self, key: u64) {
        if self.slots.values().any(|&k| k == key) {
            return;
        }
        self.pending_keys.remove(&key);
        if self.busy != Some(key) {
            for (queued_key, cancelled) in &mut self.queue {
                if *queued_key == key {
                    *cancelled = true;
                }
            }
        }
    }

    /// Advances the queue to the next non-cancelled request.
    pub fn pop_next(&mut self) -> Option<u64> {
        if self.busy.is_some() {
            return None;
        }
        while let Some((key, cancelled)) = self.queue.pop_front() {
            if cancelled || !self.pending_keys.contains_key(&key) || self.settled.contains_key(&key)
            {
                continue;
            }
            self.busy = Some(key);
            return Some(key);
        }
        None
    }

    /// Completes `key`. `None` represents `State::Unavailable` and is NEVER
    /// stored in `settled`, allowing subsequent retries to succeed (`TODO-34`).
    pub fn complete(&mut self, key: u64, outcome: Option<Result<V, String>>) {
        if self.busy == Some(key) {
            self.busy = None;
        }
        self.pending_keys.remove(&key);
        let Some(result) = outcome else {
            return;
        };
        self.clock += 1;
        let now = self.clock;
        self.settled.insert(key, (result, now));
        while self.settled.len() > self.max_entries {
            let Some(oldest) = self
                .settled
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            self.settled.remove(&oldest);
        }
    }

    pub fn retry(&mut self, key: u64) {
        self.settled.remove(&key);
    }
}

thread_local! {
    static LAST_GOOD: RefCell<LastGoodCache<Rendered>> = RefCell::new(LastGoodCache::default());
}

pub fn slot_for(entity: EntityId, offset: usize) -> RenderSlot {
    (entity.as_u64(), offset)
}

/// Requests a Mermaid/KaTeX drawing for `slot`, deduplicating identical keys
/// and cancelling stale queued requests previously issued by `slot`.
pub fn get_for_slot(
    slot: RenderSlot,
    request: &Request,
    window: &mut Window,
    cx: &mut App,
) -> State {
    crate::render_service::get_for_slot(slot, request, window, cx)
}

pub fn get(request: &Request, window: &mut Window, cx: &mut App) -> State {
    crate::render_service::get(request, window, cx)
}

pub fn cancel_slot(slot: RenderSlot) {
    crate::render_service::cancel_slot(slot);
}

/// Invalidates `request` (clearing `Failed` or transient cooldowns) and refreshes windows.
pub fn retry(request: &Request, cx: &mut App) {
    crate::render_service::invalidate(request);
    cx.refresh_windows();
}

/// Records a successful diagram frame in the bounded `LAST_GOOD` LRU cache.
pub fn record_last_good(entity: EntityId, offset: usize, rendered: &Rendered) {
    let size = rendered.image.size(0);
    let bytes = (size.width.0.max(1) as usize) * (size.height.0.max(1) as usize) * 4;
    LAST_GOOD.with(|c| {
        c.borrow_mut()
            .insert(slot_for(entity, offset), rendered.clone(), bytes)
    });
}

/// Reads the most recent good diagram frame for `(entity, offset)`, if still in LRU.
pub fn last_good(entity: EntityId, offset: usize) -> Option<Rendered> {
    LAST_GOOD.with(|c| c.borrow_mut().get(slot_for(entity, offset)))
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/platform/brokers/render.rs"]
mod unit_tests;
