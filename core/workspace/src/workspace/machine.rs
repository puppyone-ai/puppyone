//! Unified top-level **Machine** identity shared across IDE View (`FileBench`)
//! and ADE View (`Machine → Space → Card → Session`).
//!
//! Every workspace location and every ADE session library entry belongs to one
//! [`MachineId`]:
//! - [`MachineId::Local`]: the current physical computer (`This Mac` / `This computer`).
//! - [`MachineId::Cloud`]: an independent hosted PuppyOne Cloud Machine, keyed
//!   by its Cloud project ID (each Cloud Project is its own isolated Cloud
//!   computer with its own sandbox, files, and Chat Sessions; `Personal` / `Team`
//!   organizations sit above Machines as ownership, billing, and Livery metadata).
//! - [`MachineId::Remote`]: another physical computer signed into the same
//!   account (`Other Computers`, backed by a host ID).
//!
//! Serialization uses compact string keys (`"local"`, `"cloud:<id>"`,
//! `"remote:<id>"`) so existing v1/v2 ADE session libraries storing `"local"`
//! deserialize losslessly without migration loss.
use crate::workspace::cloud::{catalog::CloudEntry, machines::CloudMachine};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::path::{Path, PathBuf};

/// Synthetic workbench tab-root prefix identifying a hosted Cloud Machine tab
/// inside ADE View's unified global `AgentBench` container.
pub const CLOUD_TAB_ROOT_PREFIX: &str = "puppyone-cloud-machine://";
/// Synthetic workbench tab-root prefix identifying a Remote Host (Other
/// Computer) shared-folder tab inside ADE View's unified global `AgentBench`
/// container (`puppyone-remote-machine://<device_id>/<folder_id>`).
pub const REMOTE_TAB_ROOT_PREFIX: &str = "puppyone-remote-machine://";

/// Canonical identifier for a computer (local, hosted Cloud, or remote host)
/// shared by IDE View, Homepage, Settings, and ADE View.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MachineId {
    /// Current local computer (`This Mac` on macOS, `This computer` elsewhere).
    #[default]
    Local,
    /// Hosted Cloud Machine (`Personal Machine` or `<Team> Machine`), keyed by
    /// its Cloud organization ID (`org_id`).
    Cloud(String),
    /// Another physical computer owned by the same account (`Other Computers`),
    /// keyed by its host ID.
    Remote(String),
}

/// Navigation identity shared by the Agent and file channels. Account,
/// deployment and operation grants stay on the admitted provider lease.
#[derive(Clone, Debug, PartialEq, Eq)]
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

    pub fn machine(&self) -> MachineId {
        match self {
            Self::Local(_) => MachineId::Local,
            Self::Cloud(id) => MachineId::cloud(id.clone()),
            Self::Remote { device_id, .. } => MachineId::remote(device_id.clone()),
        }
    }
}

/// Product-level category of a [`MachineId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineKind {
    ThisComputer,
    PersonalCloud,
    TeamCloud,
    OtherComputer,
}

impl MachineId {
    pub fn cloud(org_id: impl Into<String>) -> Self {
        Self::Cloud(org_id.into())
    }

    pub fn remote(host_id: impl Into<String>) -> Self {
        Self::Remote(host_id.into())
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
        } else { raw.strip_prefix("remote:").filter(|id| !id.is_empty()).map(|id| Self::Remote(id.to_owned())) }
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

    /// Canonical synthetic tab root identifying a Remote Host shared folder
    /// (`device_id`, `folder_id`) inside ADE View's unified global `AgentBench`.
    pub fn remote_tab_root(device_id: &str, folder_id: &str) -> PathBuf {
        PathBuf::from(format!("{REMOTE_TAB_ROOT_PREFIX}{device_id}/{folder_id}"))
    }

    /// Extracts `(device_id, folder_id)` if `root` is a synthetic Remote Host
    /// tab root; returns `None` for local paths and Cloud tab roots.
    pub fn remote_target_from_tab_root(root: &Path) -> Option<(&str, &str)> {
        let rest = root.to_str()?.strip_prefix(REMOTE_TAB_ROOT_PREFIX)?;
        let (device_id, folder_id) = rest.split_once('/')?;
        if device_id.is_empty() || folder_id.is_empty() || folder_id.contains('/') {
            return None;
        }
        Some((device_id, folder_id))
    }

    /// Resolves the [`MachineId`] owning an `AgentBench` global tab root.
    pub fn from_tab_root(root: &Path) -> Self {
        if let Some(project_id) = Self::cloud_project_from_tab_root(root) {
            return Self::cloud(project_id);
        }
        if let Some((device_id, _)) = Self::remote_target_from_tab_root(root) {
            return Self::remote(device_id);
        }
        Self::Local
    }

    /// Resolves the [`MachineId`] owning a session from its target identifiers
    /// (Cloud project ID, remote host device ID, or local fallback).
    pub fn from_session_target(
        cloud_project: Option<&str>,
        remote_device: Option<&str>,
    ) -> Self {
        if let Some(project_id) = cloud_project.filter(|id| !id.is_empty()) {
            Self::cloud(project_id)
        } else if let Some(device_id) = remote_device.filter(|id| !id.is_empty()) {
            Self::remote(device_id)
        } else {
            Self::Local
        }
    }

    /// Classifies this [`MachineId`] into one of the four product machine
    /// ownership categories (`ThisComputer`, `PersonalCloud`, `TeamCloud`,
    /// `OtherComputer`) when the owning Cloud Machine is known.
    ///
    /// A [`MachineId::Cloud`] key may name either a Cloud Machine (`org_id`)
    /// directly or a Cloud Project (`project_id`) resolved via `cloud_entries`.
    /// Returns `None` only when a Cloud ID cannot yet be matched to any entry
    /// in `cloud_machines`.
    pub fn classify_known(
        &self,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[CloudMachine],
    ) -> Option<MachineKind> {
        match self {
            Self::Local => Some(MachineKind::ThisComputer),
            Self::Remote(_) => Some(MachineKind::OtherComputer),
            Self::Cloud(id) => {
                if let Some(machine) = cloud_machines.iter().find(|m| m.id == *id) {
                    return Some(machine.kind());
                }
                let org_id = cloud_entries
                    .iter()
                    .find(|entry| entry.id == *id)
                    .and_then(|entry| entry.org.as_deref())?;
                cloud_machines
                    .iter()
                    .find(|m| m.id == org_id)
                    .map(CloudMachine::kind)
            }
        }
    }

    /// Classifies this [`MachineId`] into its product-level [`MachineKind`]
    /// (`ThisComputer`, `PersonalCloud`, `TeamCloud`, or `OtherComputer`).
    ///
    /// Unmatched Cloud IDs fall back to [`MachineKind::TeamCloud`] so only an
    /// explicitly default personal space is classified as
    /// [`MachineKind::PersonalCloud`].
    pub fn classify(
        &self,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[CloudMachine],
    ) -> MachineKind {
        self.classify_known(cloud_entries, cloud_machines)
            .unwrap_or(MachineKind::TeamCloud)
    }

    /// Classifies a session directly from its target identifiers into
    /// [`MachineKind`].
    pub fn classify_session(
        cloud_project: Option<&str>,
        remote_device: Option<&str>,
        cloud_entries: &[CloudEntry],
        cloud_machines: &[CloudMachine],
    ) -> MachineKind {
        Self::from_session_target(cloud_project, remote_device)
            .classify(cloud_entries, cloud_machines)
    }
}

impl fmt::Display for MachineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.storage_key())
    }
}

impl Serialize for MachineId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.storage_key())
    }
}

impl<'de> Deserialize<'de> for MachineId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_storage_key(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown machine id: {raw}")))
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn machine_id_roundtrips_and_stays_compatible_with_legacy_local() {
        let local: MachineId = serde_json::from_str("\"local\"").unwrap();
        assert_eq!(local, MachineId::Local);
        assert_eq!(serde_json::to_string(&local).unwrap(), "\"local\"");

        let cloud = MachineId::cloud("org-team-1");
        let cloud_json = serde_json::to_string(&cloud).unwrap();
        assert_eq!(cloud_json, "\"cloud:org-team-1\"");
        assert_eq!(
            serde_json::from_str::<MachineId>(&cloud_json).unwrap(),
            cloud
        );
        assert_eq!(cloud.cloud_id(), Some("org-team-1"));

        let remote = MachineId::remote("host-studio");
        let remote_json = serde_json::to_string(&remote).unwrap();
        assert_eq!(remote_json, "\"remote:host-studio\"");
        assert_eq!(
            serde_json::from_str::<MachineId>(&remote_json).unwrap(),
            remote
        );

        assert!(serde_json::from_str::<MachineId>("\"cloud:\"").is_err());
        assert!(serde_json::from_str::<MachineId>("\"unknown\"").is_err());

        let cloud_root = MachineId::cloud_tab_root("proj-alpha");
        assert_eq!(
            MachineId::cloud_project_from_tab_root(&cloud_root),
            Some("proj-alpha")
        );
        assert_eq!(
            MachineId::from_tab_root(&cloud_root),
            MachineId::cloud("proj-alpha")
        );
        assert_eq!(
            MachineId::cloud_project_from_tab_root(Path::new("/Users/me/repo")),
            None
        );
        assert_eq!(
            MachineId::from_tab_root(Path::new("/Users/me/repo")),
            MachineId::Local
        );

        let remote_root = MachineId::remote_tab_root("dev-a", "folder-1");
        assert_eq!(
            MachineId::remote_target_from_tab_root(&remote_root),
            Some(("dev-a", "folder-1"))
        );
        assert_eq!(
            MachineId::from_tab_root(&remote_root),
            MachineId::remote("dev-a")
        );
    }

    #[test]
    fn machine_and_session_classification_covers_all_four_ownership_kinds() {
        let machines = vec![
            CloudMachine {
                id: "org-personal".into(),
                name: "Personal".into(),
                is_default: true,
                ..Default::default()
            },
            CloudMachine {
                id: "org-team".into(),
                name: "Acme Team".into(),
                is_default: false,
                ..Default::default()
            },
        ];
        let entries = vec![
            CloudEntry {
                id: "proj-personal".into(),
                name: "My Cloud Mac".into(),
                org: Some("org-personal".into()),
                ..Default::default()
            },
            CloudEntry {
                id: "proj-team".into(),
                name: "Team Studio".into(),
                org: Some("org-team".into()),
                ..Default::default()
            },
        ];

        assert_eq!(
            MachineId::Local.classify(&entries, &machines),
            MachineKind::ThisComputer
        );
        assert_eq!(
            MachineId::remote("dev-mac-mini").classify(&entries, &machines),
            MachineKind::OtherComputer
        );
        // Organization-keyed Cloud Machine IDs resolve directly.
        assert_eq!(
            MachineId::cloud("org-personal").classify(&entries, &machines),
            MachineKind::PersonalCloud
        );
        assert_eq!(
            MachineId::cloud("org-team").classify(&entries, &machines),
            MachineKind::TeamCloud
        );
        // Project-keyed Cloud Machine IDs resolve via CloudEntry.org.
        assert_eq!(
            MachineId::cloud("proj-personal").classify(&entries, &machines),
            MachineKind::PersonalCloud
        );
        assert_eq!(
            MachineId::cloud("proj-team").classify(&entries, &machines),
            MachineKind::TeamCloud
        );
        // Unknown Cloud IDs return None for classify_known and TeamCloud for classify.
        assert_eq!(
            MachineId::cloud("proj-unknown").classify_known(&entries, &machines),
            None
        );
        assert_eq!(
            MachineId::cloud("proj-unknown").classify(&entries, &machines),
            MachineKind::TeamCloud
        );

        // Session target helpers resolve to the same four kinds.
        assert_eq!(
            MachineId::classify_session(None, None, &entries, &machines),
            MachineKind::ThisComputer
        );
        assert_eq!(
            MachineId::classify_session(Some("proj-personal"), None, &entries, &machines),
            MachineKind::PersonalCloud
        );
        assert_eq!(
            MachineId::classify_session(Some("proj-team"), None, &entries, &machines),
            MachineKind::TeamCloud
        );
        assert_eq!(
            MachineId::classify_session(None, Some("dev-mac-mini"), &entries, &machines),
            MachineKind::OtherComputer
        );
        assert_eq!(
            MachineId::from_session_target(Some(""), Some("")),
            MachineId::Local
        );
    }
}
