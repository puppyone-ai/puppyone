//! Bounded byte-and-entry LRU cache for decoded media bitmaps.
use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
};

struct Entry<V> {
    value: V,
    bytes: usize,
}

/// LRU cache enforcing both a maximum resident byte budget and a maximum entry
/// count. Evictions return the displaced values so callers can release GPU
/// textures cleanly on the UI thread.
pub struct ByteBudgetLru<K, V> {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<K, Entry<V>>,
    order: VecDeque<K>,
}

impl<K: Eq + Hash + Clone, V> ByteBudgetLru<K, V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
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

    pub fn get(&mut self, key: &K) -> Option<&V> {
        if self.entries.contains_key(key) {
            self.touch(key);
            self.entries.get(key).map(|e| &e.value)
        } else {
            None
        }
    }

    /// Inserts or replaces `key` accounting for `bytes` resident memory,
    /// returning any evicted values (including a replaced prior value for `key`).
    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> Vec<V> {
        let mut evicted = Vec::new();
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
            self.order.retain(|k| k != &key);
            evicted.push(old.value);
        }

        // Evict oldest entries until inserting this item fits within budgets
        // (always allowing at least one item if `entries` is empty).
        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_entries
                || self.total_bytes.saturating_add(bytes) > self.max_bytes)
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                evicted.push(removed.value);
            }
        }

        self.entries.insert(key.clone(), Entry { value, bytes });
        self.order.push_back(key);
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        evicted
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let removed = self.entries.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        self.order.retain(|k| k != key);
        Some(removed.value)
    }

    pub fn clear(&mut self) -> Vec<V> {
        self.total_bytes = 0;
        self.order.clear();
        self.entries.drain().map(|(_, e)| e.value).collect()
    }

    fn touch(&mut self, key: &K) {
        if self.order.back() != Some(key) {
            self.order.retain(|k| k != key);
            self.order.push_back(key.clone());
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_under_byte_and_entry_budgets() {
        let mut cache: ByteBudgetLru<&'static str, u32> = ByteBudgetLru::new(3, 100);
        assert!(cache.insert("a", 1, 40).is_empty());
        assert!(cache.insert("b", 2, 40).is_empty());
        assert_eq!(cache.total_bytes(), 80);

        // Touch "a" so "b" becomes least-recently used.
        assert_eq!(cache.get(&"a"), Some(&1));

        // Adding 40B exceeds 100B budget -> evicts "b" (40B), keeps "a" + "c" (80B).
        let evicted = cache.insert("c", 3, 40);
        assert_eq!(evicted, vec![2]);
        assert_eq!(cache.total_bytes(), 80);
        assert_eq!(cache.get(&"b"), None);
        assert_eq!(cache.get(&"a"), Some(&1));

        // Replacing "a" updates byte accounting cleanly.
        let replaced = cache.insert("a", 10, 50);
        assert_eq!(replaced, vec![1]);
        assert_eq!(cache.total_bytes(), 90);
        assert_eq!(cache.get(&"a"), Some(&10));
    }
}
