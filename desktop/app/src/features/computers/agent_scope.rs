//! Only changes to the local Server's Agent grants affect the reported sessions.
//! Screen viewers, tunnel counts and connection heartbeats are independent.
use super::server_connection::LocalServerStatus;
use gpui::{App, Global};
use po_client::server_access::{agent_session::is_home_directory, protocol::Capability};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

#[derive(Default, PartialEq, Eq)]
struct Grants {
    device_id: Option<String>,
    account_id: Option<String>,
    deployment: Option<String>,
    paused: bool,
    folders: HashMap<String, PathBuf>,
}

impl Grants {
    fn from_status(status: &LocalServerStatus) -> Self {
        let owner = status.active.as_ref();
        let mut grants = Self {
            device_id: status
                .device_id
                .clone()
                .or_else(|| owner.map(|o| o.device_id.clone())),
            account_id: owner
                .or(status.registered.as_ref())
                .map(|o| o.account_id.clone()),
            deployment: status.deployment.clone(),
            paused: status.paused,
            folders: HashMap::new(),
        };
        if status.paused
            || !status.access().allows(Capability::Agent)
            || !owner.is_some_and(|o| {
                !o.account_id.is_empty()
                    && !o.device_id.is_empty()
                    && grants.device_id.as_ref() == Some(&o.device_id)
            })
        {
            return grants;
        }
        for folder in &status.folders {
            if !folder.writable || !folder.execution.agent || folder.folder_id.is_empty() {
                continue;
            }
            let Ok(root) = crate::platform::paths::canonical_user_path(&folder.root_path) else {
                continue;
            };
            if !root.is_dir() {
                continue;
            }
            // Same rule as Channel 1: a name, a client-supplied path or guest
            // sandbox support alone can never turn Home into a personal grant.
            let home = is_home_directory(&root);
            if home != folder.personal_home || (home && !status.owner_paths()) {
                continue;
            }
            grants.folders.insert(folder.folder_id.clone(), root);
        }
        grants
    }
}

#[derive(Default)]
struct ScopeState {
    grants: Grants,
    watchers: Vec<tokio::sync::mpsc::UnboundedSender<()>>,
}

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

    pub fn sync_from_status(&self, status: Option<&LocalServerStatus>) {
        let next = status.map(Grants::from_status).unwrap_or_default();
        let mut guard = self.inner.write().unwrap();
        if guard.grants == next {
            return;
        }
        guard.grants = next;
        guard.watchers.retain(|tx| tx.send(()).is_ok());
    }

    pub fn subscribe(&self) -> tokio::sync::mpsc::UnboundedReceiver<()> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.inner.write().unwrap().watchers.push(tx);
        rx
    }

    pub fn device_id(&self) -> Option<String> {
        self.inner.read().unwrap().grants.device_id.clone()
    }

    pub fn matches_publisher(&self, device: &str, api: &str, user: &str) -> bool {
        let guard = self.inner.read().unwrap();
        let grants = &guard.grants;
        grants.device_id.as_deref() == Some(device)
            && grants.account_id.as_deref() == Some(user)
            && grants.deployment.as_deref() == Some(api.trim_end_matches('/'))
    }

    /// Resolve only against verified grants, preferring the most specific one.
    pub fn resolve_shared_folder(&self, workspace_root: &Path) -> Option<(String, String)> {
        let canonical = crate::platform::paths::canonical_user_path(workspace_root).ok()?;
        let home = is_home_directory(&canonical);
        let guard = self.inner.read().unwrap();
        let grants = &guard.grants;
        let device_id = grants.device_id.clone()?;
        let folder_id = grants
            .folders
            .iter()
            .filter(|(_, root)| canonical.starts_with(root) && (!home || canonical == **root))
            .max_by_key(|(_, root)| root.as_os_str().len())
            .map(|(id, _)| id.clone())?;
        Some((device_id, folder_id))
    }

    #[cfg(test)]
    pub fn allowed_roots(&self) -> Vec<String> {
        self.inner
            .read()
            .unwrap()
            .grants
            .folders
            .values()
            .filter_map(|p| p.to_str().map(String::from))
            .collect()
    }
}

struct ScopeGlobal(SharedAgentScope);
impl Global for ScopeGlobal {}

/// Process-wide [`SharedAgentScope`] synced by [`LocalServerConnection`].
pub fn shared_agent_scope(cx: &mut App) -> SharedAgentScope {
    if let Some(existing) = cx.try_global::<ScopeGlobal>() {
        return existing.0.clone();
    }
    let scope = SharedAgentScope::new();
    cx.set_global(ScopeGlobal(scope.clone()));
    scope
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_app/computers/agent_scope.rs"]
mod integration_tests;
