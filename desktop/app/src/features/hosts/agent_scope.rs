//! This computer's shared-with-Agent folders as the App last heard them
//! from its Host (`shared + writable + execution.agent`, never `$HOME`):
//! the scope the status reporter reports in. The Host answers other
//! computers' Agents (Channel 1) from its own engine and enforces the same
//! scope there.
use super::link::HostStatus;
use crate::workspace::hosts::{agent_session::is_home_directory, protocol::Capability};
use gpui::{App, Global};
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
    inner: Arc<RwLock<ScopeState>>,
}

impl SharedAgentScope {
    fn new() -> Self {
        Self {
            inner: Arc::default(),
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
                if !status.paused
                    && status.access().allows(Capability::Agent)
                    && let Some(owner) = &status.active
                    && guard.device_id.as_ref() == Some(&owner.device_id)
                {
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
        // A saved folder preference cannot establish a live grant.
        if !guard.hydrated || guard.paused {
            return Vec::new();
        }
        guard
            .folders
            .values()
            .filter_map(|p| p.to_str().map(String::from))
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
    let scope = SharedAgentScope::new();
    cx.set_global(ScopeGlobal(scope.clone()));
    scope
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::features::hosts::link::SharedFolder;
    use crate::workspace::hosts::{access::FolderAccess, identity::Owner, registry::Execution};

    #[test]
    fn reporting_requires_a_live_matching_grant_and_a_working_sandbox() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let scope = SharedAgentScope::new();
        let mut status = HostStatus {
            active: Some(Owner {
                account_id: "a".into(),
                device_id: "one".into(),
            }),
            supported: Some(FolderAccess::personal(true, true)),
            folders: vec![SharedFolder {
                folder_id: "shared".into(),
                root_path: root.to_owned(),
                writable: true,
                execution: Execution {
                    agent: true,
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(scope.allowed_roots().is_empty());
        scope.sync_from_status(Some(&status));
        assert_eq!(
            scope.resolve_shared_folder(root),
            Some(("one".into(), "shared".into()))
        );
        for denied in [
            HostStatus {
                paused: true,
                ..status.clone()
            },
            HostStatus {
                device_id: Some("two".into()),
                ..status.clone()
            },
            HostStatus {
                supported: Some(FolderAccess::personal(true, false)),
                ..status.clone()
            },
            HostStatus {
                folders: vec![],
                ..status.clone()
            },
        ] {
            scope.sync_from_status(Some(&denied));
            assert!(scope.allowed_roots().is_empty());
        }
        status.folders[0].writable = false;
        scope.sync_from_status(Some(&status));
        assert!(scope.allowed_roots().is_empty());
        status.folders[0].writable = true;
        scope.sync_from_status(Some(&status));
        assert_eq!(scope.allowed_roots().len(), 1);
        scope.sync_from_status(None);
        assert!(scope.allowed_roots().is_empty());
        assert!(scope.device_id().is_none());
    }
}
