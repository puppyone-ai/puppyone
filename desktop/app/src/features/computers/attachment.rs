//! A read-only file picker is bound to the same account, device registration
//! and path revision until the attachment reaches its original draft.
use super::{ServerConnections, current};
use crate::workspace::Workspace;
use gpui::App;
use po_client::server_access::files as device;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct AttachmentRoot {
    pub name: String,
    device: String,
    registration: String,
    folder: String,
    revision: i64,
    hosts: Arc<ServerConnections>,
}

impl AttachmentRoot {
    pub fn capture(device: &str, folder: &str, cx: &App) -> Option<Self> {
        let catalog = current(cx)?;
        let peer = catalog.other_device(device)?;
        if !catalog.reachable(peer, cx) {
            return None;
        }
        let (remote, _) = catalog.remote_folder_for(device, Some(folder))?;
        let path = peer.readable_projects().find(|p| p.id == remote.folder)?;
        Some(Self {
            name: peer.path_label(path),
            device: remote.device,
            registration: peer.registration().to_owned(),
            folder: remote.folder,
            revision: path.revision,
            hosts: catalog.hosts()?,
        })
    }

    pub fn current(&self, cx: &App) -> bool {
        Self::capture(&self.device, &self.folder, cx).is_some_and(|other| {
            self.registration == other.registration
                && self.revision == other.revision
                && Arc::ptr_eq(&self.hosts, &other.hosts)
        })
    }

    pub fn open(&self, cx: &App) -> Option<Arc<Workspace>> {
        if !self.current(cx) {
            return None;
        }
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        let (remote, name) = current(cx)?.remote_folder_for(&self.device, Some(&self.folder))?;
        device::workspace(
            self.hosts.clone(),
            device::Opened {
                api: binding.environment.api().to_owned(),
                account: binding.user,
                device: remote.device,
                folder: remote.folder,
                name,
                host: remote.host,
                writable: false,
            },
        )
        .ok()
    }
}
