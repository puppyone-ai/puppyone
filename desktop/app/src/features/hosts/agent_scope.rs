//! This computer's shared-with-Agent folders as the App last heard them
//! from its Host (`shared + writable + execution.agent`, never `$HOME`):
//! the scope the status reporter reports in. The Host answers other
//! computers' Agents (Channel 1) from its own engine and enforces the same
//! scope there.
use super::link::HostStatus;
use crate::workspace::hosts::{
    agent_session::is_home_directory, process::state_dir, registry::Row as RegistryRow,
};
use gpui::{App, Global};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

#[derive(Default)]
struct ScopeState {
    hydrated: bool,
    paused: bool,
    device_id: Option<String>,
    /// `folder_id -> canonical root_path` for active, writable, agent-enabled folders.
    folders: HashMap<String, PathBuf>,
    /// Subscribers notified whenever sharing status, device_id, or allowed folders change.
    watchers: Vec<tokio::sync::mpsc::UnboundedSender<()>>,
}

/// Thread-safe view of this computer's currently shared, `folder.agent`-enabled
/// folders, synced from [`HostLink`]. Shared by the Window Channel 1 bridge
/// (P2/P6), P1 guest-root enforcement, and P4 status reporting.
#[derive(Clone)]
pub struct SharedAgentScope {
    state_dir: PathBuf,
    inner: Arc<RwLock<ScopeState>>,
}

#[derive(Deserialize)]
struct PersistedSharing {
    #[serde(default)]
    paused: bool,
    active: Option<crate::workspace::hosts::identity::Owner>,
}

impl SharedAgentScope {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            inner: Arc::new(RwLock::new(ScopeState::default())),
        }
    }

    /// Updates the live shared-agent folder map from `HostLink`'s latest status.
    pub fn sync_from_status(&self, status: Option<&HostStatus>) {
        {
            let mut guard = self.inner.write().unwrap();
            if let Some(status) = status {
                guard.hydrated = true;
                guard.paused = status.paused;
                guard.device_id = status
                    .device_id
                    .clone()
                    .or_else(|| status.active.as_ref().map(|a| a.device_id.clone()));
                guard.folders.clear();
                if !status.paused && status.active.is_some() {
                    for folder in &status.folders {
                        if !folder.writable || !folder.execution.agent {
                            continue;
                        }
                        if let Ok(canonical) =
                            crate::platform::paths::canonical_user_path(&folder.root_path)
                            && canonical.is_dir()
                            && !is_home_directory(&canonical)
                        {
                            guard.folders.insert(folder.folder_id.clone(), canonical);
                        }
                    }
                }
            } else {
                guard.hydrated = false;
                guard.paused = false;
                guard.device_id = None;
                guard.folders.clear();
            }
            guard.watchers.retain(|tx| tx.send(()).is_ok());
        }
    }

    /// Subscribes to notifications whenever this computer's sharing status or
    /// shared-with-agent folder set changes.
    pub fn subscribe(&self) -> tokio::sync::mpsc::UnboundedReceiver<()> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.write().unwrap().watchers.push(tx);
        rx
    }

    /// This computer's active device ID once `HostLink` has hydrated.
    pub fn device_id(&self) -> Option<String> {
        let guard = self.inner.read().unwrap();
        if !guard.hydrated {
            return None;
        }
        guard.device_id.clone()
    }

    /// Resolves `(device_id, folder_id)` for a session's `workspace_root` when
    /// it falls inside (or equals) an active, `folder.agent`-enabled shared folder.
    /// Never matches `$HOME`.
    #[allow(dead_code)]
    pub fn resolve_shared_folder(&self, workspace_root: &Path) -> Option<(String, String)> {
        if is_home_directory(workspace_root) {
            return None;
        }
        let canonical = crate::platform::paths::canonical_user_path(workspace_root).ok()?;
        if is_home_directory(&canonical) {
            return None;
        }
        let guard = self.inner.read().unwrap();
        if !guard.hydrated || guard.paused {
            return None;
        }
        let device_id = guard.device_id.clone()?;
        // Prefer the most specific (longest) shared folder root that contains `canonical`.
        let folder_id = guard
            .folders
            .iter()
            .filter(|(_, root)| canonical == **root || canonical.starts_with(root))
            .max_by_key(|(_, root)| root.as_os_str().len())
            .map(|(id, _)| id.clone())?;
        Some((device_id, folder_id))
    }

    /// Canonical paths of all currently shared, `folder.agent`-enabled folders.
    #[allow(dead_code)]
    pub fn allowed_roots(&self) -> Vec<String> {
        let guard = self.inner.read().unwrap();
        Self::compute_allowed_roots(&self.state_dir, &guard)
    }

    fn compute_allowed_roots(state_dir: &Path, guard: &ScopeState) -> Vec<String> {
        if guard.hydrated {
            if guard.paused {
                return Vec::new();
            }
            return guard
                .folders
                .values()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
        }
        Self::persisted_allowed_roots(state_dir)
    }

    fn persisted_allowed_roots(state_dir: &Path) -> Vec<String> {
        let Ok(sharing_bytes) = std::fs::read(state_dir.join("sharing.json")) else {
            return Vec::new();
        };
        let Ok(sharing) = serde_json::from_slice::<PersistedSharing>(&sharing_bytes) else {
            return Vec::new();
        };
        if sharing.paused {
            return Vec::new();
        }
        let Some(active) = sharing.active else {
            return Vec::new();
        };
        let Ok(reg_bytes) = std::fs::read(state_dir.join("host-folder-registry.json")) else {
            return Vec::new();
        };
        let Ok(rows) = serde_json::from_slice::<Vec<RegistryRow>>(&reg_bytes) else {
            return Vec::new();
        };
        rows.into_iter()
            .filter(|row| {
                row.state == "active"
                    && row.account_id == active.account_id
                    && row.device_id == active.device_id
                    && row.writable
                    && row.execution.agent
            })
            .filter_map(|row| {
                let canonical = crate::platform::paths::canonical_user_path(&row.root_path).ok()?;
                (canonical.is_dir() && !is_home_directory(&canonical))
                    .then(|| canonical.to_string_lossy().into_owned())
            })
            .collect()
    }
}

struct ScopeGlobal(SharedAgentScope);
impl Global for ScopeGlobal {}

/// Process-wide [`SharedAgentScope`] synced by [`HostLink`].
pub fn shared_agent_scope(cx: &mut App) -> SharedAgentScope {
    if let Some(existing) = cx.try_global::<ScopeGlobal>() {
        return existing.0.clone();
    }
    let dir = if cfg!(test) {
        std::env::temp_dir().join(format!("puppyone-no-host-{}", std::process::id()))
    } else {
        state_dir(&crate::platform::data_dir())
    };
    let scope = SharedAgentScope::new(dir);
    cx.set_global(ScopeGlobal(scope.clone()));
    scope
}
