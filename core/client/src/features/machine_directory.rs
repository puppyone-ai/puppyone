//! Account-scoped projection of the same registry used by desktop. No UI or FFI types.
use crate::workspace::hosts::remote::Device;
use crate::workspace::machine::{MachineRegistry, PeerView};
use std::collections::HashMap;

#[derive(Default)]
pub struct MachineDirectory {
    registry: MachineRegistry,
    links: HashMap<String, String>,
    revision: u64,
    reading: bool,
    again: bool,
    pub failed: bool,
    pub loaded: bool,
}

impl MachineDirectory {
    pub fn registry(&self) -> &MachineRegistry {
        &self.registry
    }

    pub fn peers(&self) -> impl Iterator<Item = PeerView<'_>> {
        self.registry.remote_machines()
    }

    pub fn peer(&self, device: &str) -> Option<PeerView<'_>> {
        if self.failed {
            return None;
        }
        self.registry.relay(device).map(|d| PeerView::new(d, false))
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
        if self.reading {
            self.again = true;
            return None;
        }
        self.reading = true;
        self.revision += 1;
        Some(self.revision)
    }

    /// `None` means the request failed. Keep the last known rows but deny new access until refreshed.
    pub fn finish(&mut self, revision: u64, result: Option<Vec<Device>>) -> Option<bool> {
        if !self.reading || revision != self.revision {
            return None;
        }
        self.failed = result.is_none();
        self.loaded = true;
        if let Some(devices) = result {
            self.registry.replace_devices(devices);
        }
        self.reading = std::mem::take(&mut self.again);
        Some(self.reading)
    }
}
