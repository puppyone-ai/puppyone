//! Account-scoped projection of the same registry used by desktop. No UI or FFI types.
use crate::application::computers::{MachineRegistry, PeerView};
use crate::server_access::connections::Device;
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
            ("device_revoked", 403) => Self::DeviceRevoked,
            (_, 401 | 403) => Self::Denied,
            _ => Self::Unavailable,
        }
    }

    fn retired(self) -> bool {
        matches!(self, Self::SessionRevoked | Self::DeviceRevoked)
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
        self.revision += 1;
        Some(self.revision)
    }

    /// Only an outage may retain display-only rows. A denial invalidates routes and live views.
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
                if issue != DirectoryFailure::Unavailable {
                    self.registry.replace_devices(Vec::new());
                }
                if issue.retired() {
                    self.again = false;
                }
                Some(issue)
            }
        };
        self.reading = std::mem::take(&mut self.again);
        Some(self.reading)
    }
}
