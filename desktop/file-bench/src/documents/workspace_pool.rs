//! Symmetric multi-machine warm Cloud workspace index (`WorkspacePool`) for
//! `Runtime` (`src/file_bench/workbench/runtime.rs`).
//!
//! Peers with `MachinePool` (Agent Hubs) so switching between visited Cloud
//! Machines (`Cloud A → Cloud B → Cloud A`) reuses already-authorized, healthy
//! `Host` workspaces at `0ms` instead of rerunning `opening::prepare` network
//! handshakes on every switch.
//!
//! Security & lease invariants:
//! - Every entry is scoped to an [`AuthorityKey`] derived from the signed-in
//!   account `Binding` (`environment`, `user`, `instance`, `epoch`). Any sign-out,
//!   account switch, or auth epoch change misses automatically and clears the pool.
//! - Callers verify `!ws.lost()` before adopting a pooled host; invalidated
//!   leases evict immediately so the next open cleanly re-prepares.
use po_client::cloud_access::account::model::Binding;
use std::collections::{HashMap, VecDeque};

/// Default LRU cap for warm Cloud workspaces retained per window.
pub const MAX_WARM_CLOUD_WORKSPACES: usize = 6;

/// Account/session scope binding a pooled Cloud workspace to its exact
/// authorization epoch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AuthorityKey {
    pub environment: String,
    pub user: String,
    pub instance: uuid::Uuid,
    pub epoch: u64,
}

impl AuthorityKey {
    pub fn from_binding(binding: &Binding) -> Self {
        Self {
            environment: format!("{:?}", binding.environment),
            user: binding.user.clone(),
            instance: binding.instance,
            epoch: binding.epoch,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PoolEntry {
    authority: AuthorityKey,
    host_key: String,
}

/// Bounded LRU map from Cloud `project_id` to its live retained `Host` key in
/// `Runtime::hosts`.
#[derive(Debug)]
pub struct WorkspacePool {
    cap: usize,
    entries: HashMap<String, PoolEntry>,
    mru: VecDeque<String>,
}

impl Default for WorkspacePool {
    fn default() -> Self {
        Self::with_capacity(MAX_WARM_CLOUD_WORKSPACES)
    }
}

impl WorkspacePool {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: HashMap::new(),
            mru: VecDeque::new(),
        }
    }

    /// Read-only check for a warm Cloud `host_key` matching `(authority, project_id)`
    /// without mutating LRU order.
    pub fn peek(&self, authority: &AuthorityKey, project_id: &str) -> Option<&str> {
        let entry = self.entries.get(project_id)?;
        (&entry.authority == authority).then_some(entry.host_key.as_str())
    }

    /// Looks up a warm Cloud `host_key` for `(authority, project_id)`.
    ///
    /// If an entry exists under a different authority (e.g. account switched),
    /// the entire stale pool is cleared before returning `None`.
    pub fn lookup(&mut self, authority: &AuthorityKey, project_id: &str) -> Option<String> {
        let entry = self.entries.get(project_id)?;
        if &entry.authority != authority {
            self.clear();
            return None;
        }
        let host_key = entry.host_key.clone();
        self.touch(project_id);
        Some(host_key)
    }

    /// Records a live authorized Cloud `host_key` for `(authority, project_id)`.
    /// Returns any evicted `(project_id, host_key)` pairs if capacity was exceeded.
    pub fn record(
        &mut self,
        authority: AuthorityKey,
        project_id: String,
        host_key: String,
    ) -> Vec<(String, String)> {
        if self
            .entries
            .values()
            .next()
            .is_some_and(|first| first.authority != authority)
        {
            self.clear();
        }
        self.entries.insert(
            project_id.clone(),
            PoolEntry {
                authority,
                host_key,
            },
        );
        self.touch(&project_id);
        let mut evicted = Vec::new();
        while self.mru.len() > self.cap {
            if let Some(oldest) = self.mru.pop_back()
                && let Some(removed) = self.entries.remove(&oldest)
            {
                evicted.push((oldest, removed.host_key));
            }
        }
        evicted
    }

    /// Evicts every pooled Cloud project for which `keep(project_id, host_key)`
    /// returns `false`, returning the evicted `project_id`s.
    pub fn retain_projects(&mut self, keep: impl Fn(&str, &str) -> bool) -> Vec<String> {
        let stale: Vec<String> = self
            .entries
            .iter()
            .filter(|(pid, entry)| !keep(pid, &entry.host_key))
            .map(|(pid, _)| pid.clone())
            .collect();
        for pid in &stale {
            self.evict_project(pid);
        }
        stale
    }

    /// Evicts a specific Cloud project (e.g. when its workbench lease is lost).
    pub fn evict_project(&mut self, project_id: &str) {
        self.entries.remove(project_id);
        self.mru.retain(|p| p != project_id);
    }

    /// Evicts whichever Cloud project points to `host_key` (e.g. when `Runtime`
    /// unloads a clean background host).
    pub fn evict_host(&mut self, host_key: &str) {
        let matched: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.host_key == host_key)
            .map(|(pid, _)| pid.clone())
            .collect();
        for pid in matched {
            self.evict_project(&pid);
        }
    }

    /// Drops every pooled Cloud workspace (called on sign-out or revocation).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.mru.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn touch(&mut self, project_id: &str) {
        self.mru.retain(|p| p != project_id);
        self.mru.push_front(project_id.to_owned());
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/editor/unit/po_file_bench/documents/workspace_pool.rs"]
mod unit_tests;
