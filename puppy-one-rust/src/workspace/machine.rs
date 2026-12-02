//! Unified top-level **Machine** identity shared across IDE View (`FileBench`)
//! and ADE View (`Machine → Space → Card → Session`).
//!
//! Every workspace location and every ADE session library entry belongs to one
//! [`MachineId`]:
//! - [`MachineId::Local`]: the current physical computer (`This Mac` / `This computer`).
//! - [`MachineId::Cloud`]: a hosted PuppyOne Cloud Machine (`Personal Machine`
//!   or `<Team> Machine`, backed by a Cloud organization ID with its own
//!   livery, members, billing plan, and Cloud projects).
//! - [`MachineId::Remote`]: another physical computer signed into the same
//!   account (`Other Computers`, backed by a host ID).
//!
//! Serialization uses compact string keys (`"local"`, `"cloud:<id>"`,
//! `"remote:<id>"`) so existing v1/v2 ADE session libraries storing `"local"`
//! deserialize losslessly without migration loss.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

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
        } else if let Some(id) = raw.strip_prefix("remote:").filter(|id| !id.is_empty()) {
            Some(Self::Remote(id.to_owned()))
        } else {
            None
        }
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
mod tests {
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
    }
}
