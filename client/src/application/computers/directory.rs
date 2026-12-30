//! Account-scoped projection of the same registry used by desktop. No UI or FFI types.
use super::{Device, Folder, LocalMachine, MachineRegistry, PeerView};
use po_contracts::server::{ServerError, protocol::Capability};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectoryFailure {
    SessionRevoked,
    DeviceRevoked,
    Denied,
    Unavailable,
}

impl DirectoryFailure {
    pub fn from_catalog(code: &str, status: u16) -> Self {
        match (code, status) {
            ("session_revoked", 403) => Self::SessionRevoked,
            ("device_revoked" | "computer_removed", 403) => Self::DeviceRevoked,
            (_, 408 | 425 | 429 | 499) => Self::Unavailable,
            (_, 400..=499) => Self::Denied,
            _ => Self::Unavailable,
        }
    }

    pub fn retired(self) -> bool {
        matches!(self, Self::SessionRevoked | Self::DeviceRevoked)
    }
}

impl From<ServerError> for DirectoryFailure {
    fn from(error: ServerError) -> Self {
        Self::from_catalog(&error.code, error.status)
    }
}

/// Opaque lifetimes for view caches and handles. These keys are never sent
/// to the Server and never substitute for the registry's capability check.
struct PeerAdmission {
    registration: String,
    id: String,
    folders: HashMap<String, FolderAdmission>,
}

/// Each uninterrupted capability has its own lifetime. Dropping Write does
/// not invalidate a read-only preview. Restoring it never reactivates an old
/// writer, even if the Server returns the same folder revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderAdmission {
    revision: i64,
    home: bool,
    keys: HashMap<Capability, String>,
}

impl FolderAdmission {
    fn update(folder: &Folder, previous: Option<Self>) -> Self {
        let mut old = previous
            .filter(|entry| entry.revision == folder.revision && entry.home == folder.is_home)
            .map(|entry| entry.keys)
            .unwrap_or_default();
        let keys = folder
            .access()
            .capabilities()
            .into_iter()
            .map(|capability| {
                let key = old
                    .remove(&capability)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                (capability, key)
            })
            .collect();
        Self {
            revision: folder.revision,
            home: folder.is_home,
            keys,
        }
    }

    pub fn key(&self, capability: Capability) -> Option<&str> {
        self.keys.get(&capability).map(String::as_str)
    }

    pub fn retains(&self, previous: &Self, capability: Capability) -> bool {
        self.key(capability)
            .is_some_and(|id| previous.key(capability) == Some(id))
    }
}

#[derive(Default)]
pub struct ComputerDirectory {
    registry: MachineRegistry,
    admissions: HashMap<String, PeerAdmission>,
    links: HashMap<String, String>,
    revision: u64,
    reading: bool,
    again: bool,
    pub failure: Option<DirectoryFailure>,
    pub loaded: bool,
}

impl ComputerDirectory {
    pub fn registry(&self) -> &MachineRegistry {
        &self.registry
    }

    /// Invalidate outstanding responses even if the next login belongs to the
    /// same user. Only the stable, locally observed profile ID survives.
    pub fn reset(&mut self) {
        self.registry.clear_account();
        self.admissions.clear();
        self.links.clear();
        self.cancel_read();
        self.loaded = false;
        self.failure = None;
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    pub fn observe_local(&mut self, local: LocalMachine) -> bool {
        let changed = self.registry.observe_local(local);
        if changed {
            self.reconcile_admissions();
        }
        changed
    }

    pub fn set_managed(&mut self, devices: std::collections::HashSet<String>) -> bool {
        let changed = self.registry.set_managed(devices);
        if changed {
            self.reconcile_admissions();
        }
        changed
    }

    /// Revocation wins over any list request that began before it.
    pub fn remove(&mut self, device: &str) -> Option<Device> {
        self.cancel_read();
        let removed = self.registry.remove_device(device)?;
        self.admissions.remove(&removed.id);
        Some(removed)
    }

    pub fn admission(&self, device: &str) -> Option<&str> {
        Some(&self.admissions.get(device)?.id)
    }

    pub fn folder_admission(&self, device: &str, folder: &str) -> Option<&FolderAdmission> {
        self.admissions.get(device)?.folders.get(folder)
    }

    fn reconcile_admissions(&mut self) {
        let mut old = std::mem::take(&mut self.admissions);
        for device in self.registry.peers() {
            let mut current = old
                .remove(&device.id)
                .filter(|entry| entry.registration == device.registration())
                .unwrap_or_else(|| PeerAdmission {
                    registration: device.registration().to_owned(),
                    id: uuid::Uuid::new_v4().to_string(),
                    folders: HashMap::new(),
                });
            let mut folders = std::mem::take(&mut current.folders);
            for folder in device.shared_paths() {
                let admission = FolderAdmission::update(folder, folders.remove(&folder.id));
                current.folders.insert(folder.id.clone(), admission);
            }
            self.admissions.insert(device.id.clone(), current);
        }
    }

    pub fn cancel_read(&mut self) {
        self.reading = false;
        self.again = false;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn peers(&self) -> impl Iterator<Item = PeerView<'_>> {
        self.registry.remote_machines()
    }

    pub fn peer(&self, device: &str) -> Option<PeerView<'_>> {
        if self.failure.is_some() {
            return None;
        }
        self.registry.relay(device).map(|d| PeerView::new(d, false))
    }

    /// UI addresses are stable. Only the current registration may be used on the wire.
    pub fn registration(&self, id: &str) -> Option<&str> {
        let peer = self.peer(id)?;
        peer.reachable().then(|| peer.device.registration())
    }

    pub fn link(&mut self, project: &str, device: Option<String>) -> bool {
        if let Some(id) = device {
            self.links.insert(project.into(), id);
        } else {
            self.links.remove(project);
        }
        self.set_managed(self.links.values().cloned().collect())
    }

    pub fn retain_projects(&mut self, keep: impl Fn(&str) -> bool) {
        self.links.retain(|id, _| keep(id));
        self.set_managed(self.links.values().cloned().collect());
    }

    pub fn begin(&mut self) -> Option<u64> {
        // A new login gets a new directory. Polling cannot restore a retired login.
        if self.failure.is_some_and(DirectoryFailure::retired) {
            return None;
        }
        if self.reading {
            self.again = true;
            return None;
        }
        self.reading = true;
        self.revision = self.revision.wrapping_add(1);
        Some(self.revision)
    }

    /// Accept a result and reconcile the same login's active connections.
    /// A stale completion must have no effects on a replacement pool.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish_connected(
        &mut self,
        revision: u64,
        result: Result<Vec<Device>, DirectoryFailure>,
        pool: &crate::server_access::connections::ServerConnections,
    ) -> Option<bool> {
        if !self.reading || self.revision != revision {
            return None;
        }
        if let Ok(devices) = &result {
            self.retired_paths(devices)
                .into_iter()
                .for_each(|id| pool.close(&id));
            pool.observe_catalog(devices);
        } else if !matches!(result, Err(DirectoryFailure::Unavailable)) {
            pool.close_all();
        }
        self.finish(revision, result)
    }

    /// A folder handle is bound to the same registration and exact grant.
    /// Reinstallation or loss of a capability cannot inherit an opened handle.
    pub fn retired_paths(&self, devices: &[Device]) -> Vec<String> {
        let mut retired = vec![];
        for old in self.registry.peers() {
            let current = devices.iter().find(|d| {
                d.id == old.id && d.registration() == old.registration() && self.registry.is_peer(d)
            });
            for path in old.shared_paths() {
                if current
                    .and_then(|d| d.resolve_folder(Some(&path.id), Capability::Read))
                    .is_none_or(|now| !now.same_grant(path))
                {
                    retired.push(path.id.clone());
                }
            }
        }
        retired
    }

    /// Only an outage may retain display-only rows. A denial invalidates routes and live views.
    /// `Some(true)` asks the caller to start a fresh read via `begin` while it
    /// still holds the directory. A ticket may be consumed exactly once.
    pub fn finish(
        &mut self,
        revision: u64,
        result: Result<Vec<Device>, DirectoryFailure>,
    ) -> Option<bool> {
        if !self.reading || revision != self.revision {
            return None;
        }
        self.loaded = true;
        self.failure = match result {
            Ok(devices) => {
                self.registry.replace_devices(devices);
                self.reconcile_admissions();
                None
            }
            Err(issue) => {
                if issue == DirectoryFailure::Unavailable {
                    self.registry.disconnect();
                } else {
                    self.registry.replace_devices(Vec::new());
                    self.admissions.clear();
                }
                if issue.retired() {
                    self.again = false;
                }
                Some(issue)
            }
        };
        self.reading = false;
        Some(std::mem::take(&mut self.again))
    }
}

/// Fetching inventory never dials a computer, lends the local Server a login
/// or grants a capability. Only an accepted answer may reconcile live routes.
#[cfg(not(target_arch = "wasm32"))]
pub async fn read_inventory(
    connections: &crate::server_access::connections::ServerConnections,
) -> Result<Vec<Device>, ServerError> {
    connections.inventory().await
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn load_inventory(
    account: &dyn crate::cloud_access::gateway::AccessGateway,
) -> Result<Vec<Device>, ServerError> {
    super::parse_catalog(&account.catalog()?)
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/application/computers/directory.rs"]
mod unit_tests;
