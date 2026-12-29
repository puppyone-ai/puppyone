//! The account's computer directory and local folder shortcuts. A cloud
//! computer keeps its legacy project ID across changes of runtime or view.
//! Its organization owns the subscription, never the connection address.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::read_projects;

use super::services::segment;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComputerId<'a>(pub &'a str);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrganizationId<'a>(pub &'a str);

/// Validate the additive identity against the original API fields. Old
/// authorized listings may have no owner. Never infer it from the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudComputerRef<'a> {
    pub id: ComputerId<'a>,
    pub owner: Option<OrganizationId<'a>>,
}

impl<'a> CloudComputerRef<'a> {
    pub fn read(row: &'a Value) -> Option<Self> {
        let id = segment(row["id"].as_str()?).ok()?;
        let owner = match row.get("org_id") {
            Some(value) if !value.is_null() => Some(OrganizationId(segment(value.as_str()?).ok()?)),
            _ => None,
        };
        if let Some(computer) = row.get("computer")
            && (computer["kind"] != "cloud"
                || computer["id"].as_str()? != id
                || computer["organization_id"].as_str()? != owner?.0)
        {
            return None;
        }
        Some(Self {
            id: ComputerId(id),
            owner,
        })
    }
}

/// A local recent project with its hydrated metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalEntry {
    pub path: String,
    pub name: String,
    /// Milliseconds since the epoch; `None` is unknown.
    pub modified: Option<i64>,
    /// Hydration finished and its locator is trusted for the configured API.
    pub trusted_locator: Option<super::locator::Locator>,
    /// The id this folder was opened to the owner's other computers under.
    pub shared_folder_id: Option<String>,
}
/// One authorized Cloud Project from `GET /projects/`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudEntry {
    pub id: String,
    pub name: String,
    /// The space that holds it (`org_id`), when the catalog states it.
    pub org: Option<String>,
    pub updated: Option<i64>,
    /// `computer_platform`: runs Windows; anything else is Linux.
    pub windows: bool,
    /// False for a missing or malformed capability list. An explicit empty
    /// list is a verified denial, even though both cases grant no actions.
    pub capabilities_known: bool,
    /// `projectAllows(project, "project.settings.manage")`.
    pub can_rename: bool,
    /// `projectAllows(project, "project.delete")`.
    pub can_delete: bool,
    /// Explicit authority to read and edit this computer's access list.
    pub can_manage_members: bool,
    /// Cloud-persisted visual identity (`projects.appearance`), when present.
    pub appearance: Option<super::projects::ProjectAppearance>,
}
/// `GET /projects/`: every Cloud Project this account may open.
pub fn projects_request() -> po_contracts::cloud::ApiRequest {
    po_contracts::cloud::ApiRequest {
        idempotency_key: None,
        method: http::Method::GET,
        path: "/projects/".into(),
        query: vec![("include_access_counts".into(), "false".into())],
        body: None,
    }
}

/// An RFC 3339 time as Unix milliseconds.
pub fn parse_time(value: &serde_json::Value) -> Option<i64> {
    let text = value.as_str()?;
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// Omit conflicting IDs entirely. A stale second row must never supply
/// permissions or ownership to a different computer.
pub fn parse_projects(value: &Value) -> Vec<CloudEntry> {
    use std::collections::HashMap;
    let mut entries = Vec::<Option<CloudEntry>>::new();
    let mut seen = HashMap::new();
    for p in value["data"].as_array().into_iter().flatten() {
        let Some(id) = p["id"].as_str() else { continue };
        let entry = CloudComputerRef::read(p).map(|identity| {
            let capabilities = p["capabilities"]
                .as_array()
                .filter(|values| values.iter().all(Value::is_string));
            let allows = |capability: &str| {
                capabilities.is_some_and(|c| c.iter().any(|v| v.as_str() == Some(capability)))
            };
            CloudEntry {
                id: identity.id.0.to_owned(),
                name: p["name"].as_str().unwrap_or("Cloud computer").to_owned(),
                org: identity.owner.map(|o| o.0.to_owned()),
                updated: parse_time(&p["updated_at"]),
                windows: p["computer_platform"] == "windows",
                capabilities_known: capabilities.is_some(),
                can_rename: allows("project.settings.manage"),
                can_delete: allows("project.delete"),
                can_manage_members: allows("project.member.manage"),
                appearance: p
                    .get("appearance")
                    .filter(|v| v.is_object())
                    .and_then(|v| serde_json::from_value(v.clone()).ok()),
            }
        });
        if let Some(&index) = seen.get(id) {
            if entries[index] != entry {
                entries[index] = None;
            }
        } else {
            seen.insert(id, entries.len());
            entries.push(entry);
        }
    }
    entries.into_iter().flatten().collect()
}

impl CloudEntry {
    pub fn connection_target(&self) -> Option<crate::application::computers::ConnectionTarget> {
        segment(&self.id)
            .ok()
            .map(crate::application::computers::ConnectionTarget::cloud)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// A local folder.
    Local,
    /// A local folder that has its own Cloud project.
    Linked,
    /// A Cloud project.
    CloudOnly,
}
/// `linkedCloudProject`: the Cloud project a folder was put in the Cloud as.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    pub id: String,
    pub name: String,
}
/// `cloudActions`: what this account may do to a Cloud project's entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub rename: bool,
    pub delete: bool,
}
/// A folder on another of the owner's computers (`ComputerDirectoryFolder` with
/// its device): listed with that computer's name and what it allows; while
/// the computer is offline or paused it stays listed and cannot be opened.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteFolder {
    pub device: String,
    /// The other computer's name, for "On {host}".
    pub computer_name: String,
    pub folder: String,
    pub writable: bool,
    /// What that computer allows in this folder, as last listed.
    pub capabilities: Vec<String>,
    pub online: bool,
    pub paused: bool,
}
impl RemoteFolder {
    pub fn available(&self) -> bool {
        self.online && !self.paused
    }
}
/// `ProjectHomeItem`.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub label: String,
    /// Present only on a local folder's entry.
    pub local_path: Option<String>,
    /// Present only on a Cloud project's own entry.
    pub cloud_project: Option<String>,
    /// A local folder's link to its own Cloud project.
    pub linked: Option<Linked>,
    /// A Cloud project's permitted changes.
    pub actions: Option<Actions>,
    pub modified: Option<i64>,
    /// `cloudOrganizationId`: the space a Cloud project's entry belongs to.
    pub cloud_organization: Option<String>,
    /// `hostFolderId`: the id a local folder was opened to the owner's other
    /// computers under, as recorded when it was shared.
    pub shared_folder_id: Option<String>,
    /// Present only on a folder of another computer's entry.
    pub remote: Option<RemoteFolder>,
}
impl Item {
    pub fn location(&self) -> Location {
        match (&self.local_path, &self.linked) {
            (Some(_), Some(_)) => Location::Linked,
            (Some(_), None) => Location::Local,
            _ => Location::CloudOnly,
        }
    }

    /// Unified [`ConnectionTarget`](crate::application::computers::ConnectionTarget) holding this item.
    pub fn connection_target(&self) -> Option<crate::application::computers::ConnectionTarget> {
        if let Some(remote) = &self.remote {
            return Some(crate::application::computers::ConnectionTarget::remote(
                remote.device.clone(),
            ));
        }
        if self.local_path.is_some() {
            return Some(crate::application::computers::ConnectionTarget::Local);
        }
        self.cloud_organization
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(crate::application::computers::ConnectionTarget::cloud)
    }
}

/// `latestProjectModifiedAt`.
pub fn latest(values: impl IntoIterator<Item = Option<i64>>) -> Option<i64> {
    values.into_iter().flatten().max()
}

/// `buildHomepageProjects` uses the timestamps already present on directory rows.
pub fn build(
    local: &[LocalEntry],
    cloud: &[CloudEntry],
) -> Vec<Item> {
    let mut items: Vec<Item> = local
        .iter()
        .map(|entry| {
            // A scoped checkout is not linked to the catalog's project root.
            let linked = entry
                .trusted_locator
                .as_ref()
                .filter(|l| l.scope.is_none())
                .and_then(|l| cloud.iter().find(|c| c.id == l.project))
                .map(|c| Linked {
                    id: c.id.clone(),
                    name: c.name.clone(),
                });
            Item {
                id: format!("local:{}", entry.path),
                label: entry.name.clone(),
                local_path: Some(entry.path.clone()),
                cloud_project: None,
                linked,
                actions: None,
                modified: entry.modified,
                cloud_organization: None,
                shared_folder_id: entry.shared_folder_id.clone(),
                remote: None,
            }
        })
        .collect();
    for project in cloud {
        items.push(Item {
            id: format!("cloud:{}", project.id),
            label: project.name.clone(),
            local_path: None,
            cloud_project: Some(project.id.clone()),
            linked: None,
            actions: Some(Actions {
                rename: project.can_rename,
                delete: project.can_delete,
            }),
            modified: project.updated,
            cloud_organization: project.org.clone(),
            shared_folder_id: None,
            remote: None,
        });
    }
    items.sort_by(|a, b| {
        b.modified
            .unwrap_or(0)
            .cmp(&a.modified.unwrap_or(0))
            .then_with(|| label_order(&a.label, &b.label))
            .then_with(|| a.id.cmp(&b.id))
    });
    items
}

/// `localeCompare` for names: letters first regardless of case; on a tie
/// lowercase sorts before uppercase, as ICU's tertiary strength does.
fn label_order(a: &str, b: &str) -> std::cmp::Ordering {
    let swapped = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_uppercase() {
                    c.to_lowercase().next().unwrap_or(c)
                } else {
                    c.to_uppercase().next().unwrap_or(c)
                }
            })
            .collect()
    };
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| swapped(a).cmp(&swapped(b)))
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/cloud_access/catalog.rs"]
mod unit_tests;
