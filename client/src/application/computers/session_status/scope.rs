//! Only changes to the local Server's Agent grants affect the reported sessions.
//! Screen viewers, tunnel counts and connection heartbeats are independent.
use crate::server_access::{
    agent_session::is_home_directory, local::LocalServerStatus, protocol::Capability,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default, PartialEq, Eq)]
pub(super) struct Grants {
    device_id: Option<String>,
    account_id: Option<String>,
    deployment: Option<String>,
    paused: bool,
    folders: HashMap<String, PathBuf>,
}

impl Grants {
    fn from_status(status: &LocalServerStatus) -> Self {
        let owner = status.active.as_ref();
        let registration = owner.or(status.registered.as_ref());
        if let Some(registered) = registration
            && (registered.account_id.is_empty()
                || registered.device_id.is_empty()
                || status
                    .device_id
                    .as_ref()
                    .is_some_and(|d| *d != registered.device_id)
                || status.registered.as_ref().is_some_and(|r| r != registered))
        {
            // During handoff the socket can still know the old Agent owner.
            // Neither an empty inventory nor a heartbeat may use mixed identities.
            return Self::default();
        }
        let mut grants = Self {
            device_id: status
                .device_id
                .clone()
                .or_else(|| owner.map(|o| o.device_id.clone())),
            account_id: registration.map(|o| o.account_id.clone()),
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
    pub(super) fn device_for(&self, api: &str, user: &str) -> Option<&str> {
        self.device_id.as_deref().filter(|id| {
            !id.is_empty()
                && self.account_id.as_deref() == Some(user)
                && self.deployment.as_deref() == Some(api.trim_end_matches('/'))
        })
    }

    /// Resolve only against verified grants, preferring the most specific one.
    pub(super) fn resolve_shared_folder(&self, workspace_root: &Path) -> Option<(String, String)> {
        let canonical = crate::platform::paths::canonical_user_path(workspace_root).ok()?;
        let home = is_home_directory(&canonical);
        let grants = self;
        let device_id = grants.device_id.clone()?;
        let folder_id = grants
            .folders
            .iter()
            .filter(|(_, root)| canonical.starts_with(root) && (!home || canonical == **root))
            .max_by_key(|(_, root)| root.as_os_str().len())
            .map(|(id, _)| id.clone())?;
        Some((device_id, folder_id))
    }
}

/// One immutable grants snapshot per change. A publisher can observe a
/// revocation while blocked on IPC, even if the same grants are restored.
#[derive(Clone)]
pub struct SharedAgentScope {
    inner: tokio::sync::watch::Sender<Arc<Grants>>,
}

impl Default for SharedAgentScope {
    fn default() -> Self {
        Self {
            inner: tokio::sync::watch::channel(Arc::default()).0,
        }
    }
}

impl SharedAgentScope {
    pub fn sync_from_status(&self, status: Option<&LocalServerStatus>) {
        let next = status.map(Grants::from_status).unwrap_or_default();
        self.inner.send_if_modified(|current| {
            if **current == next {
                return false;
            }
            *current = Arc::new(next);
            true
        });
    }

    pub(super) fn subscribe(&self) -> tokio::sync::watch::Receiver<Arc<Grants>> {
        self.inner.subscribe()
    }

    #[cfg(test)]
    pub fn device_id(&self) -> Option<String> {
        self.inner.borrow().device_id.clone()
    }

    #[cfg(test)]
    pub fn matches_publisher(&self, device: &str, api: &str, user: &str) -> bool {
        self.inner.borrow().device_for(api, user) == Some(device)
    }

    #[cfg(test)]
    pub fn resolve_shared_folder(&self, workspace_root: &Path) -> Option<(String, String)> {
        self.inner.borrow().resolve_shared_folder(workspace_root)
    }

    #[cfg(test)]
    pub fn allowed_roots(&self) -> Vec<String> {
        self.inner
            .borrow()
            .folders
            .values()
            .filter_map(|p| p.to_str().map(String::from))
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_client/application/computers/session_status/scope.rs"]
mod integration_tests;
