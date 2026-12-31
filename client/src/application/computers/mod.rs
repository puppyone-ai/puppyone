//! DeviceId identifies one Server profile or managed VM across clients.
//! ConnectionTarget is a client-relative navigation address. Keep its legacy
//! local / remote:<id> / cloud:<project> serialization for saved workspaces.
//! Only MachineRegistry resolves an address to an admitted connection.
#[cfg(not(target_arch = "wasm32"))]
pub mod access;
pub mod attached_devices;
mod capabilities;
mod catalog;
pub use catalog::{Device, Folder, RelayRoute, parse_catalog};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use catalog::valid_id;
#[cfg(not(target_arch = "wasm32"))]
pub mod cloud;
#[cfg(not(target_arch = "wasm32"))]
pub mod commands;
#[cfg(not(target_arch = "wasm32"))]
pub mod remote_commands;
pub mod directory;
pub mod identity;
#[cfg(not(target_arch = "wasm32"))]
pub mod presence;
pub mod projection;
#[cfg(not(target_arch = "wasm32"))]
pub mod registration;
#[cfg(not(target_arch = "wasm32"))]
pub mod session_status;
#[cfg(not(target_arch = "wasm32"))]
pub mod sharing;
pub use capabilities::{Availability, Module, Operation};
mod registry;
pub use registry::{LocalMachine, MachineRegistry, MachineRoute, PeerPresence, PeerView};

use crate::cloud_access::{catalog::CloudEntry, organizations::OrganizationMembership};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::path::{Path, PathBuf};

/// Account and transport independent. Never a credential or an access grant.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn personal(profile: uuid::Uuid) -> Self {
        Self(profile.to_string())
    }

    pub fn cloud(project: &str) -> Self {
        Self(format!("vm:{project}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Synthetic workbench tab-root prefix identifying a hosted Cloud Machine tab
/// inside ADE View's unified global `AgentBench` container.
pub const CLOUD_TAB_ROOT_PREFIX: &str = "puppyone-cloud-machine://";
/// Synthetic workbench tab-root prefix identifying a remote computer (Other
/// Computer) shared-folder tab inside ADE View's unified global `AgentBench`
/// container (`puppyone-remote-machine://<device_id>/<folder_id>`).
pub const REMOTE_TAB_ROOT_PREFIX: &str = "puppyone-remote-machine://";

/// A persisted navigation target relative to this client. Local is usable
/// offline without registration. The same personal Server's stable device ID
/// is reported by DeviceIdentity and is Remote only on another computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConnectionTarget {
    /// Current local computer (`This Mac` on macOS, `This computer` elsewhere).
    #[default]
    Local,
    /// Hosted Cloud Machine (`Personal Machine` or `<Team> Machine`), keyed by
    /// its Cloud project ID.
    Cloud(String),
    /// Another physical computer owned by the same account (`Other Computers`),
    /// keyed by its DeviceId.
    Remote(String),
}

/// Navigation identity shared by the Agent and file channels. Account,
/// deployment and operation grants stay on the admitted provider lease.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTarget {
    Local(PathBuf),
    Cloud(String),
    Remote {
        device_id: String,
        folder_id: String,
    },
}

impl WorkspaceTarget {
    pub fn cloud_project(&self) -> Option<&str> {
        match self {
            Self::Cloud(id) => Some(id.as_str()),
            Self::Local(_) | Self::Remote { .. } => None,
        }
    }

    pub fn local_root(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path.as_path()),
            Self::Cloud(_) | Self::Remote { .. } => None,
        }
    }

    pub fn remote_target(&self) -> Option<(&str, &str)> {
        match self {
            Self::Remote {
                device_id,
                folder_id,
            } => Some((device_id.as_str(), folder_id.as_str())),
            Self::Local(_) | Self::Cloud(_) => None,
        }
    }

    /// UUID spelling is case-insensitive. A device alone cannot identify a folder.
    pub fn matches_remote(&self, device: &str, folder: &str) -> bool {
        !device.is_empty()
            && !folder.is_empty()
            && self.remote_target().is_some_and(|(d, f)| {
                d.eq_ignore_ascii_case(device) && f.eq_ignore_ascii_case(folder)
            })
    }

    pub fn machine(&self) -> ConnectionTarget {
        match self {
            Self::Local(_) => ConnectionTarget::Local,
            Self::Cloud(id) => ConnectionTarget::cloud(id.clone()),
            Self::Remote { device_id, .. } => ConnectionTarget::remote(device_id.clone()),
        }
    }
}

/// Product-level category of a [`ConnectionTarget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineKind {
    ThisComputer,
    Cloud,
    OtherComputer,
}

impl ConnectionTarget {
    pub fn cloud(computer_id: impl Into<String>) -> Self {
        Self::Cloud(computer_id.into())
    }

    pub fn remote(device_id: impl Into<String>) -> Self {
        Self::Remote(device_id.into())
    }

    pub const fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    pub const fn is_cloud(&self) -> bool {
        matches!(self, Self::Cloud(_))
    }

    pub const fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    pub fn cloud_id(&self) -> Option<&str> {
        match self {
            Self::Cloud(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn remote_id(&self) -> Option<&str> {
        match self {
            Self::Remote(id) => Some(id.as_str()),
            _ => None,
        }
    }

    /// Stable string key for persistence, debug selectors, and GPUI element IDs.
    pub fn storage_key(&self) -> String {
        match self {
            Self::Local => "local".to_owned(),
            Self::Cloud(id) => format!("cloud:{id}"),
            Self::Remote(id) => format!("remote:{id}"),
        }
    }

    pub fn parse_storage_key(raw: &str) -> Option<Self> {
        if raw == "local" {
            Some(Self::Local)
        } else if let Some(id) = raw.strip_prefix("cloud:").filter(|id| !id.is_empty()) {
            Some(Self::Cloud(id.to_owned()))
        } else {
            raw.strip_prefix("remote:")
                .filter(|id| !id.is_empty())
                .map(|id| Self::Remote(id.to_owned()))
        }
    }

    /// Canonical synthetic tab root identifying a Cloud Machine (`project_id`)
    /// inside ADE View's unified global `AgentBench` container.
    pub fn cloud_tab_root(project_id: &str) -> PathBuf {
        PathBuf::from(format!("{CLOUD_TAB_ROOT_PREFIX}{project_id}"))
    }

    /// Extracts the Cloud Machine `project_id` if `root` is a synthetic Cloud
    /// Machine tab root; returns `None` for normal local filesystem paths.
    pub fn cloud_project_from_tab_root(root: &Path) -> Option<&str> {
        root.to_str()?
            .strip_prefix(CLOUD_TAB_ROOT_PREFIX)
            .filter(|id| !id.is_empty())
    }

    /// Canonical synthetic tab root identifying a remote computer shared folder
    /// (`device_id`, `folder_id`) inside ADE View's unified global `AgentBench`.
    pub fn remote_tab_root(device_id: &str, folder_id: &str) -> PathBuf {
        PathBuf::from(format!("{REMOTE_TAB_ROOT_PREFIX}{device_id}/{folder_id}"))
    }

    /// Extracts `(device_id, folder_id)` if `root` is a synthetic remote computer
    /// tab root; returns `None` for local paths and Cloud tab roots.
    pub fn remote_target_from_tab_root(root: &Path) -> Option<(&str, &str)> {
        let rest = root.to_str()?.strip_prefix(REMOTE_TAB_ROOT_PREFIX)?;
        let (device_id, folder_id) = rest.split_once('/')?;
        if device_id.is_empty() || folder_id.is_empty() || folder_id.contains('/') {
            return None;
        }
        Some((device_id, folder_id))
    }

    /// Resolves the [`ConnectionTarget`] owning an `AgentBench` global tab root.
    pub fn from_tab_root(root: &Path) -> Self {
        if let Some(project_id) = Self::cloud_project_from_tab_root(root) {
            return Self::cloud(project_id);
        }
        if let Some((device_id, _)) = Self::remote_target_from_tab_root(root) {
            return Self::remote(device_id);
        }
        Self::Local
    }

    /// Resolves the [`ConnectionTarget`] owning a session from its target identifiers
    /// (Cloud project ID, remote computer ID, or local fallback).
    pub fn from_session_target(cloud_project: Option<&str>, remote_device: Option<&str>) -> Self {
        if let Some(project_id) = cloud_project.filter(|id| !id.is_empty()) {
            Self::cloud(project_id)
        } else if let Some(device_id) = remote_device.filter(|id| !id.is_empty()) {
            Self::remote(device_id)
        } else {
            Self::Local
        }
    }

    /// Resolve a computer category using current membership.
    /// Only an authorized computer can link a saved cloud address to its
    /// owning organization. IDs can collide across the two namespaces.
    pub fn classify_known(
        &self,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[OrganizationMembership],
    ) -> Option<MachineKind> {
        match self {
            Self::Local => Some(MachineKind::ThisComputer),
            Self::Remote(_) => Some(MachineKind::OtherComputer),
            Self::Cloud(id) => {
                let org_id = cloud_entries
                    .iter()
                    .find(|entry| entry.id == *id)
                    .and_then(|entry| entry.org.as_deref())?;
                cloud_machines
                    .iter()
                    .find(|m| m.id == org_id)
                    .map(|_| MachineKind::Cloud)
            }
        }
    }

    /// This display category conveys no permissions. Use `classify_known`
    /// to distinguish resolved records from legacy addresses.
    pub fn classify(
        &self,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[OrganizationMembership],
    ) -> MachineKind {
        self.classify_known(cloud_entries, cloud_machines)
            .unwrap_or(MachineKind::Cloud)
    }

    /// Classifies a session directly from its target identifiers into
    /// [`MachineKind`].
    pub fn classify_session(
        cloud_project: Option<&str>,
        remote_device: Option<&str>,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[OrganizationMembership],
    ) -> MachineKind {
        Self::from_session_target(cloud_project, remote_device)
            .classify(cloud_entries, cloud_machines)
    }
}

impl fmt::Display for ConnectionTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.storage_key())
    }
}

impl Serialize for ConnectionTarget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.storage_key())
    }
}

impl<'de> Deserialize<'de> for ConnectionTarget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_storage_key(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown connection target: {raw}")))
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/application/computers/targets.rs"]
mod unit_tests;
