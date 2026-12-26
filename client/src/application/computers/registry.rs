//! The client's machine directory. Discovery publishes metadata, never opens
//! a connection. One directory per client, one remote snapshot per sign-in.
//! A local profile is still here when the account snapshot is empty.
use super::{ConnectionTarget, DeviceId};
use crate::{
    cloud_access::catalog::CloudEntry,
    server_access::protocol::Capability,
    application::computers::{Device, Folder},
};
use std::collections::HashSet;
use uuid::Uuid;

/// IPC supplies the persistent DeviceId even without a login. Enrollment
/// aliases are meaningful only for the authenticated owner and deployment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalMachine {
    pub device_id: Option<Uuid>,
    pub current: Option<String>,
    pub previous: Option<String>,
    pub resolving: bool,
}

impl LocalMachine {
    pub fn contains(&self, device: &str) -> bool {
        self.device_id
            .is_some_and(|id| uuid::Uuid::parse_str(device) == Ok(id))
            || self
                .current
                .iter()
                .chain(&self.previous)
                .any(|id| !id.is_empty() && id.eq_ignore_ascii_case(device))
    }
}

/// Classification of a device registration. A historical local alias has
/// no route. A VM may only be selected by its authorized project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MachineRoute<'a> {
    LocalIpc(&'a LocalMachine),
    Relay(&'a Device),
    VmGateway(&'a CloudEntry),
}

impl MachineRoute<'_> {
    pub fn device_id(self) -> Option<DeviceId> {
        match self {
            Self::LocalIpc(local) => local.device_id.map(DeviceId::personal),
            Self::Relay(d) => Some(DeviceId(d.id.clone())),
            Self::VmGateway(project) => Some(DeviceId::cloud(&project.id)),
        }
    }

    pub fn target(self) -> ConnectionTarget {
        match self {
            Self::LocalIpc(_) => ConnectionTarget::Local,
            Self::Relay(d) => ConnectionTarget::remote(d.id.to_ascii_lowercase()),
            Self::VmGateway(project) => ConnectionTarget::cloud(project.id.clone()),
        }
    }
}

/// Device visibility, admitted paths and the ability to request a screen are independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PeerPresence {
    Online,
    Offline,
    Paused,
}

pub struct PeerView<'a> {
    pub device: &'a Device,
    pub presence: PeerPresence,
    pub paths: Vec<&'a Folder>,
}

impl<'a> PeerView<'a> {
    pub fn new(device: &'a Device, disconnected: bool) -> Self {
        let presence = if device.paused() {
            PeerPresence::Paused
        } else if device.state == "active" && device.online && !disconnected {
            PeerPresence::Online
        } else {
            PeerPresence::Offline
        };
        let mut ids = HashSet::new();
        let mut paths = device.shared_paths().collect::<Vec<_>>();
        // Ambiguous grants cannot be used, but the machine still exists.
        if device.folders.iter().any(|f| !ids.insert(f.id.to_ascii_lowercase())) {
            paths.clear();
        }
        Self { device, presence, paths }
    }

    pub fn reachable(&self) -> bool { self.presence == PeerPresence::Online }

    pub fn path(&self, id: &str, need: Capability) -> Option<&'a Folder> {
        if !self.reachable() || self.paths.is_empty() { return None; }
        self.device.resolve_folder(Some(id), need)
    }
}

/// Keep the wire snapshot intact. Local aliases and VM links can arrive
/// after the snapshot, in either order. No folder or capability is copied
/// from a suppressed route to another.
#[derive(Default)]
pub struct MachineRegistry {
    local: LocalMachine,
    devices: Vec<Device>,
    managed: HashSet<String>,
}

impl MachineRegistry {
    pub fn local(&self) -> &LocalMachine {
        &self.local
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// An authority boundary invalidates every account-derived identifier.
    pub fn clear_account(&mut self) {
        self.devices.clear();
        self.managed.clear();
        self.local = LocalMachine {
            device_id: self.local.device_id,
            ..Default::default()
        };
    }

    /// Keep known aliases through a transient reconnect of this profile.
    /// A completed answer (including a revocation) replaces them immediately.
    pub fn observe_local(&mut self, mut next: LocalMachine) -> bool {
        if next.device_id.is_none() {
            next.device_id = self.local.device_id;
        }
        if self.local == next
            || (next.resolving
                && self.local.current.is_some()
                && self.local.device_id == next.device_id)
        {
            return false;
        }
        self.local = next;
        true
    }

    pub fn set_managed(&mut self, links: HashSet<String>) -> bool {
        let links: HashSet<String> = links
            .into_iter()
            .map(|mut id| {
                id.make_ascii_lowercase();
                id
            })
            .collect();
        if self.managed == links {
            return false;
        }
        self.managed = links;
        true
    }

    pub fn replace_devices(&mut self, devices: Vec<Device>) {
        self.devices = super::catalog::unique_devices(
            devices
                .into_iter()
                .filter_map(|mut device| {
                    if device.managed_by.is_none() {
                        device.id.make_ascii_lowercase();
                    }
                    (!device.id.is_empty() && device.state != "revoked").then_some(device)
                })
                .collect(),
        );
    }

    /// A missed poll can preserve names and history, but the last observed
    /// routes must not be used for a new session until a successful read.
    pub(super) fn disconnect(&mut self) {
        for device in &mut self.devices {
            device.online = false;
            if let Some(routes) = &mut device.routes {
                routes.clear();
            }
        }
    }

    pub fn remove_device(&mut self, id: &str) -> Option<Device> {
        let pos = self
            .devices
            .iter()
            .position(|d| d.id.eq_ignore_ascii_case(id))?;
        Some(self.devices.remove(pos))
    }

    fn personal(&self, d: &Device) -> bool {
        d.managed_by.is_none()
            && !self.managed.contains(d.registration())
            && !self.managed.contains(&d.id)
    }

    fn registration(&self, id: &str) -> Option<&Device> {
        self.devices
            .iter()
            .find(|d| d.matches_address(id) && self.personal(d))
    }

    /// Status streams may announce a new device before the next catalog.
    /// An event can refresh the directory, but it cannot create a route.
    pub fn excludes_status(&self, id: &str) -> bool {
        if self.local.contains(id) || self.managed.contains(&id.to_ascii_lowercase()) {
            return true;
        }
        let mut known = false;
        for device in self.devices.iter().filter(|d| d.matches_address(id)) {
            if !self.is_peer(device) {
                return true;
            }
            known = true;
        }
        self.local.resolving && !known
    }

    /// A pending registration only makes legacy addresses ambiguous. Two
    /// distinct stable profile IDs already rule out a connection to ourselves.
    pub fn is_peer(&self, d: &Device) -> bool {
        let identified = self.local.device_id.is_some_and(|id| !id.is_nil())
            && !d.id.eq_ignore_ascii_case(d.registration());
        (!self.local.resolving || identified)
            && !self.local.contains(&d.id)
            && !self.local.contains(d.registration())
            && self.personal(d)
    }

    pub fn can_list_peers(&self) -> bool {
        !self.local.resolving || self.peers().next().is_some()
    }

    /// For clients with no local IPC endpoint. Never create a synthetic local machine.
    pub fn remote_machines(&self) -> impl Iterator<Item = PeerView<'_>> {
        self.peers().map(|device| PeerView::new(device, false))
    }

    pub fn this_registration(&self) -> Option<&Device> {
        let current = self.local.current.as_deref()?;
        self.registration(current).filter(|d| {
            d.registration().eq_ignore_ascii_case(current)
                && (d.id == d.registration()
                    || self
                        .local
                        .device_id
                        .is_some_and(|id| Uuid::parse_str(&d.id) == Ok(id)))
        })
    }

    /// For display/selection. Always prefer IPC for the verified current
    /// enrollment. Callers holding a remote grant must use relay() instead.
    pub fn device_route(&self, id: &str) -> Option<MachineRoute<'_>> {
        // Legacy tabs can address the current registration. Resolve the
        // alias once, then select the connection using the canonical ID.
        if !self.local.resolving
            && self
                .local
                .current
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(id))
        {
            return Some(MachineRoute::LocalIpc(&self.local));
        }
        let canonical = self.registration(id).map_or(id, |d| d.id.as_str());
        let id = DeviceId::personal(Uuid::parse_str(canonical).ok()?);
        self.connection_for(&id, &[])
    }

    /// Resolve by identity on this client, independent of where a session began.
    pub fn connection_for<'a>(
        &'a self,
        id: &DeviceId,
        projects: &'a [CloudEntry],
    ) -> Option<MachineRoute<'a>> {
        if let Some(project) = id.as_str().strip_prefix("vm:") {
            return projects
                .iter()
                .find(|p| !p.id.is_empty() && p.id == project)
                .map(MachineRoute::VmGateway);
        }
        let local = MachineRoute::LocalIpc(&self.local);
        if local.device_id().as_ref() == Some(id) {
            return Some(local);
        }
        self.peers()
            .find(|d| d.id == id.as_str())
            .map(MachineRoute::Relay)
    }

    pub fn peers(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| self.is_peer(d))
    }

    /// Local comes first. VM creation placeholders belong to the view, never
    /// the registry. Project admission is supplied by the project catalog.
    pub fn routes<'a>(
        &'a self,
        projects: &'a [CloudEntry],
    ) -> impl Iterator<Item = MachineRoute<'a>> {
        let mut seen = HashSet::new();
        std::iter::once(MachineRoute::LocalIpc(&self.local))
            .chain(
                projects
                    .iter()
                    .filter(move |p| !p.id.is_empty() && seen.insert(&p.id))
                    .map(MachineRoute::VmGateway),
            )
            .chain(self.peers().map(MachineRoute::Relay))
    }

    pub fn relay(&self, id: &str) -> Option<&Device> {
        match self.device_route(id)? {
            MachineRoute::Relay(device) => Some(device),
            _ => None,
        }
    }

    pub fn resolve_path(
        &self,
        id: &str,
        folder: Option<&str>,
        need: Capability,
    ) -> Option<(&Device, &Folder)> {
        let device = self.relay(id)?;
        let peer = PeerView::new(device, false);
        if !peer.reachable() || peer.paths.is_empty() { return None; }
        Some((device, device.resolve_folder(folder, need)?))
    }
}
