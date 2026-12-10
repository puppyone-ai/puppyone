//! Window-process Channel 1 bridge host (`agent-bridge.sock`).
//!
//! Runs `HostAgentSessionService` inside the Window process backed by the
//! Window's single `AgentHostHandle` (never starting a second Agent runtime)
//! and enforces P6 folder visibility (`shared + writable + execution.agent`,
//! never `$HOME`) on every incoming connection and request.
use super::{
    agent_executor::{HOST_VIRTUAL_WINDOW_ID, build_window_host_agent_executor},
    link::{HostStatus, global as host_link},
};
use crate::agent::host::agent_host::AgentHostHandle;
use crate::workspace::hosts::{
    agent_session::{BridgeAllow, HostAgentSessionService, is_home_directory, serve_window_bridge},
    process::state_dir,
    registry::Row as RegistryRow,
    remote::runtime,
};
use gpui::{App, Global};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};
use tokio::sync::watch;

#[derive(Default)]
struct ScopeState {
    hydrated: bool,
    paused: bool,
    device_id: Option<String>,
    /// `folder_id -> canonical root_path` for active, writable, agent-enabled folders.
    folders: HashMap<String, PathBuf>,
    /// Window process's single `AgentHostHandle`, synced whenever shared folders change.
    agent_host: Option<AgentHostHandle>,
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

    /// Attaches the Window process's single [`AgentHostHandle`] and immediately
    /// registers `HOST_VIRTUAL_WINDOW_ID` as a remote guest scoped strictly to
    /// the currently allowed shared-with-agent folders.
    pub fn attach_agent_host(&self, handle: AgentHostHandle) {
        let roots = {
            let mut guard = self.inner.write().unwrap();
            guard.agent_host = Some(handle.clone());
            Self::compute_allowed_roots(&self.state_dir, &guard)
        };
        handle.configure_remote_guest(HOST_VIRTUAL_WINDOW_ID, roots);
    }

    /// Updates the live shared-agent folder map from `HostLink`'s latest status.
    pub fn sync_from_status(&self, status: Option<&HostStatus>) {
        let sync_target = {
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
            guard.agent_host.clone().map(|handle| {
                let roots = Self::compute_allowed_roots(&self.state_dir, &guard);
                (handle, roots)
            })
        };
        if let Some((handle, roots)) = sync_target {
            handle.configure_remote_guest(HOST_VIRTUAL_WINDOW_ID, roots);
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

    /// Returns `true` iff `(folder_id, folder_root)` is a real, non-`$HOME`
    /// directory currently shared with `folder.agent` enabled.
    pub fn allows(&self, folder_id: &str, folder_root: &Path) -> bool {
        if folder_id.trim().is_empty() || !folder_root.is_dir() || is_home_directory(folder_root) {
            return false;
        }
        let Ok(canonical) = crate::platform::paths::canonical_user_path(folder_root) else {
            return false;
        };
        if is_home_directory(&canonical) {
            return false;
        }
        let guard = self.inner.read().unwrap();
        if guard.hydrated {
            return !guard.paused && guard.folders.get(folder_id) == Some(&canonical);
        }
        drop(guard);
        self.allows_from_persisted_registry(folder_id, &canonical)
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

    fn allows_from_persisted_registry(&self, folder_id: &str, canonical_root: &Path) -> bool {
        let Ok(sharing_bytes) = std::fs::read(self.state_dir.join("sharing.json")) else {
            return false;
        };
        let Ok(sharing) = serde_json::from_slice::<PersistedSharing>(&sharing_bytes) else {
            return false;
        };
        if sharing.paused {
            return false;
        }
        let Some(active) = sharing.active else {
            return false;
        };
        let Ok(reg_bytes) = std::fs::read(self.state_dir.join("host-folder-registry.json")) else {
            return false;
        };
        let Ok(rows) = serde_json::from_slice::<Vec<RegistryRow>>(&reg_bytes) else {
            return false;
        };
        rows.into_iter().any(|row| {
            row.state == "active"
                && row.account_id == active.account_id
                && row.device_id == active.device_id
                && row.folder_id == folder_id
                && row.writable
                && row.execution.agent
                && crate::platform::paths::canonical_user_path(&row.root_path)
                    .is_ok_and(|r| r == canonical_root && !is_home_directory(&r))
        })
    }
}

struct ScopeGlobal(SharedAgentScope);
impl Global for ScopeGlobal {}

struct BridgeGlobal {
    _shutdown: watch::Sender<bool>,
}
impl Global for BridgeGlobal {}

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

/// Starts the Window process's local Channel 1 bridge (`agent-bridge.sock`)
/// backed by the Window's single `AgentHostHandle`.
pub fn start_window_agent_bridge(cx: &mut App) {
    if !crate::workspace::hosts::AVAILABLE || cfg!(test) {
        return;
    }
    // The Host process answers Channel 1 from its own engine.
    if super::host_engine::enabled() {
        return;
    }
    if cx.try_global::<BridgeGlobal>().is_some() {
        return;
    }
    let scope = shared_agent_scope(cx);
    let handle = match crate::features::session_ports::agent_host(cx) {
        Ok(handle) => handle,
        Err(error) => {
            po_platform::diagnosticln!("Unable to start Window Agent bridge: {error}");
            return;
        }
    };
    let executor = build_window_host_agent_executor(handle.clone());
    scope.attach_agent_host(handle.clone());
    super::status_reporter::start_window_status_reporter(cx, handle, scope.clone());
    let service = Arc::new(HostAgentSessionService::new(executor));
    let dir = state_dir(&crate::platform::data_dir());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let allow: BridgeAllow = {
        let scope = scope.clone();
        Arc::new(move |folder_id, folder_root| scope.allows(folder_id, folder_root))
    };
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let done_rx = Arc::new(std::sync::Mutex::new(Some(done_rx)));
    runtime().spawn(async move {
        if let Err(error) = serve_window_bridge(dir, service, allow, shutdown_rx).await {
            po_platform::diagnosticln!("Window Agent bridge stopped with error: {error}");
        }
        let _ = done_tx.send(());
    });
    let quit_tx = shutdown_tx.clone();
    let quit_rx = done_rx.clone();
    cx.on_app_quit(move |_| {
        let _ = quit_tx.send(true);
        if let Some(rx) = quit_rx.lock().unwrap().take() {
            let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
        }
        async {}
    })
    .detach();
    cx.set_global(BridgeGlobal {
        _shutdown: shutdown_tx,
    });
    // Ensure `HostLink` connects to any already-running Host so `SharedAgentScope`
    // hydrates promptly.
    let link = host_link(cx);
    link.update(cx, |s, cx| s.ensure(false, cx));
}
