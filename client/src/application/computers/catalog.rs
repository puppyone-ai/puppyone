//! Normalize a signed-in account's personal devices. A catalog row
//! identifies a computer and available grants. It never opens a connection.
use po_contracts::server::{ServerError, protocol::Capability};
use serde::Deserialize;
use serde_json::Value;

pub(crate) fn valid_id(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|id| id.hyphenated().to_string() == value.to_lowercase())
        && value.len() == 36
}

/// One of the owner's computers in `GET /hosts`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RelayRoute {
    pub instance_id: uuid::Uuid,
    pub epoch: uuid::Uuid,
}

/// One Machine, including a snapshot of its currently usable transports.
/// None denotes an older catalog. An empty list explicitly means no route.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Device {
    #[serde(default, deserialize_with = "relay_routes")]
    pub routes: Option<Vec<RelayRoute>>,
    /// Canonical DeviceId after catalog normalization.
    pub id: String,
    /// Replaceable authority address. Legacy catalogs used id for both.
    #[serde(default)]
    pub registration_id: String,
    pub name: String,
    #[serde(default)]
    pub platform: String,
    /// Provider association, never an authorization decision.
    #[serde(default)]
    pub managed_by: Option<String>,
    /// Absent on servers that cannot synchronize the inbound pause setting.
    #[serde(default)]
    pub inbound_paused: Option<bool>,
    /// "active" or "paused".
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default, deserialize_with = "folders")]
    pub folders: Vec<Folder>,
    /// Absent on older deployments. An empty array means the host has no saved entries.
    #[serde(default, deserialize_with = "super::attached_devices::directory::deserialize")]
    pub attachments: Option<Vec<super::attached_devices::Attachment>>,
    #[serde(default)]
    pub exec_grant: Option<String>,
    /// Deployment rollout narrows the catalog; never a grant.
    #[serde(default)]
    pub client_disabled: Vec<String>,
}

/// A folder a computer offers, with what it allows.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Folder {
    pub id: String,
    /// Presentation only. Every access still resolves the exact folder ID.
    #[serde(default)]
    pub is_home: bool,
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default, deserialize_with = "known_capabilities")]
    pub capabilities: Vec<Capability>,
}
// A malformed grant is unusable. It cannot hide the entire computer.
fn folders<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Folder>, D::Error> {
    Ok(Value::deserialize(d)?
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect())
}
/// Capabilities this App knows; anything newer is ignored, never guessed.
fn known_capabilities<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Capability>, D::Error> {
    let values = Vec::<Value>::deserialize(d)?;
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}
fn relay_routes<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<RelayRoute>>, D::Error> {
    let routes = Vec::<Value>::deserialize(d)?;
    Ok(Some(
        routes
            .into_iter()
            .filter(|r| r["kind"] == "relay")
            .filter_map(|r| serde_json::from_value(r).ok())
            .collect(),
    ))
}

pub(super) fn matches(value: &str, id: &str, name: &str) -> bool {
    if uuid::Uuid::try_parse(value).is_ok() {
        id.eq_ignore_ascii_case(value)
    } else {
        value == name
    }
}

pub(super) fn personal(device: &Device) -> bool {
    device.managed_by.is_none() && !device.id.starts_with("vm:")
}

impl Device {
    /// Match an unambiguous personal device against a fixed directory snapshot.
    pub fn resolve_personal<'a>(
        devices: &'a [Device],
        computer: &str,
    ) -> Result<&'a Device, &'static str> {
        let mut candidates = devices.iter().filter(|d| matches(computer, &d.id, &d.name));
        let device = candidates
            .next()
            .ok_or("computer_not_found: Check the computer name or ID.")?;
        if candidates.next().is_some() {
            return Err("computer_ambiguous: Specify the computer ID.");
        }
        if !personal(device) {
            return Err("wrong_target: Only personal computers support this operation.");
        }
        Ok(device)
    }

    pub fn registration(&self) -> &str {
        if self.registration_id.is_empty() {
            &self.id
        } else {
            &self.registration_id
        }
    }

    pub fn matches_address(&self, id: &str) -> bool {
        self.id.eq_ignore_ascii_case(id) || self.registration().eq_ignore_ascii_case(id)
    }

    pub fn paused(&self) -> bool {
        self.state == "paused" || self.inbound_paused == Some(true)
    }

    /// Offline path groups can still show known chats. This metadata must not
    /// be used to open a channel. resolve_folder rechecks liveness and consent.
    pub fn shared_paths(&self) -> impl Iterator<Item = &Folder> {
        self.folders
            .iter()
            .filter(|f| self.state == "active" && f.state == "active" && f.access().read)
    }

    /// Native paths are optional and may be unavailable until the first
    /// authorized listing. Keep even same-name siblings distinguishable.
    pub fn path_label(&self, folder: &Folder) -> String {
        let width = self
            .shared_paths()
            .filter(|p| p.id != folder.id && p.name.eq_ignore_ascii_case(&folder.name))
            .map(|p| {
                let common =
                    p.id.bytes()
                        .rev()
                        .zip(folder.id.bytes().rev())
                        .take_while(|(a, b)| a == b)
                        .count();
                (common + 1).max(4)
            })
            .max();
        match width {
            Some(n) => {
                let id = folder
                    .id
                    .get(folder.id.len().saturating_sub(n)..)
                    .unwrap_or(&folder.id);
                format!("{} · {id}", folder.name)
            }
            None => folder.name.clone(),
        }
    }

    /// Only active, readable projects belong in the computer picker.
    pub fn readable_projects(&self) -> impl Iterator<Item = &Folder> {
        self.shared_paths()
            .filter(|_| self.online && self.inbound_paused != Some(true))
    }

    /// Navigation has no implicit preference for a more powerful grant. Once
    /// remembered, a missing project requires another explicit user choice.
    pub fn entry_project(&self, remembered: Option<&str>) -> Option<&Folder> {
        if let Some(id) = remembered {
            return self.resolve_folder(Some(id), Capability::Read);
        }
        if let Some(home) = self.readable_projects().find(|p| p.is_home) {
            return Some(home);
        }
        let mut projects = self.readable_projects();
        let only = projects.next()?;
        projects.next().is_none().then_some(only)
    }

    /// Resolve once for the file tree, tools and Agent. Explicit requests never
    /// drift to a sibling folder when an earlier grant disappears.
    pub fn resolve_folder(&self, requested: Option<&str>, need: Capability) -> Option<&Folder> {
        use crate::application::computers::Operation;
        let eligible_folder = |folder: &&Folder| {
            if self.managed_by.is_some() || self.id.starts_with("vm:") {
                return self.online
                    && self.state == "active"
                    && folder.state == "active"
                    && folder.access().allows(need);
            }
            let id = &folder.id;
            self.availability(match need {
                Capability::Read => Operation::Read(id),
                Capability::Write => Operation::Write(id),
                Capability::Agent => Operation::Agent(id),
                Capability::Git => Operation::Git(id),
                Capability::Shell => Operation::Terminal(id),
            })
            .ready()
        };
        let mut eligible = self.folders.iter().filter(eligible_folder);
        match requested {
            Some(id) => self.exact_folder(id).filter(eligible_folder),
            None => eligible
                .clone()
                .find(|f| f.access().execution.agent)
                .or_else(|| eligible.next()),
        }
    }
}

impl Folder {
    /// A label is presentation only. A different revision or capability set
    /// requires a fresh handle even when the stable folder id is unchanged.
    pub(super) fn same_grant(&self, other: &Self) -> bool {
        self.id == other.id
            && self.revision == other.revision
            && self.access() == other.access()
            && self.is_home == other.is_home
    }

    pub fn access(&self) -> po_contracts::server::access::FolderAccess {
        po_contracts::server::access::FolderAccess::from_grants(&self.capabilities)
    }
    pub fn paused(&self) -> bool {
        self.state == "paused"
    }
    pub fn writable(&self) -> bool {
        self.access().write
    }
    pub fn agent(&self) -> bool {
        self.access().execution.agent
    }
}
/// The catalog's computers with valid identities; names are display text.
pub fn parse_catalog(value: &Value) -> Result<Vec<Device>, ServerError> {
    let devices = value["devices"]
        .as_array()
        .ok_or_else(|| ServerError::new("file_operation_failed"))?;
    let rows = devices
        .iter()
        .filter_map(|row| {
            let mut d = serde_json::from_value::<Device>(row.clone()).ok()?;
            if !valid_id(&d.id)
                || uuid::Uuid::parse_str(&d.id).ok()?.is_nil()
                || d.name.trim().is_empty()
                || !matches!(d.state.as_str(), "" | "active" | "paused")
                || row
                    .get("registration_id")
                    .is_some_and(|_| !d.registration_id.eq_ignore_ascii_case(&d.id))
            {
                return None;
            }
            d.id.make_ascii_lowercase();
            d.registration_id = d.id.clone();
            if let Some(identity) = row.get("device_id") {
                let id = identity.as_str()?;
                if id.starts_with("vm:") && id.len() > 3 {
                    d.managed_by = Some("cloud".into());
                    d.id = id.to_owned();
                } else {
                    if !valid_id(id) || uuid::Uuid::parse_str(id).ok()?.is_nil() {
                        return None;
                    }
                    d.id = id.to_ascii_lowercase();
                }
            }
            d.platform = match d.platform.as_str() {
                "win32" | "windows" => "win32",
                "darwin" | "macos" => "darwin",
                "linux" => "linux",
                // Legacy native catalogs without a platform are still navigable.
                "" => "",
                _ => return None,
            }
            .to_owned();
            Some(d)
        })
        .map(|mut d| {
            if let Some(routes) = &mut d.routes {
                if !d.online {
                    routes.clear();
                }
                d.online &= !routes.is_empty();
            }
            d.name = d.name.trim().chars().take(120).collect();
            super::attached_devices::directory::normalize(&mut d);
            d.folders
                .retain(|f| valid_id(&f.id) && !f.name.trim().is_empty());
            let personal_home =
                d.managed_by.is_none() && d.folders.iter().filter(|f| f.is_home).count() == 1;
            if d.client_disabled.iter().any(|key| key == "files") {
                d.folders.clear();
            }
            if d.client_disabled.iter().any(|key| key == "exec") {
                d.exec_grant = None;
            }
            for folder in &mut d.folders {
                folder.capabilities.retain(|cap| {
                    let key = match cap {
                        Capability::Agent => "agent",
                        Capability::Shell => "terminal",
                        Capability::Git => "git",
                        _ => return true,
                    };
                    !d.client_disabled.iter().any(|disabled| disabled == key)
                });
                folder.is_home &= personal_home;
                folder.id = folder.id.to_lowercase();
                folder.name = folder.name.trim().chars().take(120).collect();
            }
            d
        })
        .collect();
    Ok(unique_devices(rows))
}

/// Exact repeated rows from a paged/legacy response coalesce. If an address
/// might identify two different personal registrations, neither gets a route.
/// Managed VM mirrors have a separate namespace and never enter the peer list.
pub(super) fn unique_devices(devices: Vec<Device>) -> Vec<Device> {
    use std::collections::{HashMap, HashSet};
    let mut addresses = HashMap::new();
    let mut conflicts = HashSet::new();
    let mut duplicates = HashSet::new();
    let mut offline = HashSet::new();
    for (index, device) in devices.iter().enumerate() {
        let managed = device.managed_by.is_some();
        for address in [device.id.as_str(), device.registration()] {
            let key = (managed, address.to_ascii_lowercase());
            let first = *addresses.entry(key).or_insert(index);
            if first != index {
                let prior = &devices[first];
                if prior == device {
                    duplicates.insert(index);
                } else if prior.online != device.online && {
                    // Page boundaries can race a disconnect. Keep one
                    // display-only row if all non-liveness fields agree.
                    let mut row = device.clone();
                    row.online = prior.online;
                    row.routes.clone_from(&prior.routes);
                    row == *prior
                } {
                    offline.insert(first);
                    duplicates.insert(index);
                } else {
                    conflicts.insert(first);
                    conflicts.insert(index);
                }
            }
        }
    }
    devices
        .into_iter()
        .enumerate()
        .filter_map(|(index, mut d)| {
            if offline.contains(&index) {
                d.online = false;
                if let Some(routes) = &mut d.routes {
                    routes.clear();
                }
            }
            (!conflicts.contains(&index) && !duplicates.contains(&index)).then_some(d)
        })
        .collect()
}
