//! Account-scoped projection of the same registry used by desktop. No UI or FFI types.
use super::{Device, LocalMachine, MachineRegistry, PeerView};
use po_contracts::server::ServerError;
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

#[derive(Default)]
pub struct ComputerDirectory {
    registry: MachineRegistry,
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
        self.links.clear();
        self.cancel_read();
        self.loaded = false;
        self.failure = None;
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    pub fn observe_local(&mut self, local: LocalMachine) -> bool {
        self.registry.observe_local(local)
    }

    pub fn set_managed(&mut self, devices: std::collections::HashSet<String>) -> bool {
        self.registry.set_managed(devices)
    }

    /// Revocation wins over any list request that began before it.
    pub fn remove(&mut self, device: &str) -> Option<Device> {
        self.cancel_read();
        self.registry.remove_device(device)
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
        self.registry
            .set_managed(self.links.values().cloned().collect())
    }

    pub fn retain_projects(&mut self, keep: impl Fn(&str) -> bool) {
        self.links.retain(|id, _| keep(id));
        self.registry
            .set_managed(self.links.values().cloned().collect());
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
        use po_contracts::server::protocol::Capability;
        let mut retired = vec![];
        for old in self.registry.peers() {
            let current = devices.iter().find(|d| {
                d.id == old.id && d.registration() == old.registration() && self.registry.is_peer(d)
            });
            for path in old.shared_paths() {
                if current
                    .and_then(|d| d.resolve_folder(Some(&path.id), Capability::Read))
                    .is_none_or(|now| {
                        now.revision != path.revision
                            || now.capabilities != path.capabilities
                            || now.is_home != path.is_home
                    })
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
                None
            }
            Err(issue) => {
                if issue == DirectoryFailure::Unavailable {
                    self.registry.disconnect();
                } else {
                    self.registry.replace_devices(Vec::new());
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
