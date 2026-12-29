//! Project publication and Cloud workbench lifecycle.
#[cfg(not(target_arch = "wasm32"))]
pub mod publication;

use super::{
    organizations::Member,
    services::{Client, Error, Result, decode, segment, unwrap},
};
#[cfg(not(target_arch = "wasm32"))]
use super::computers::sandbox::{self, CloudSandbox, SandboxSettings};
use po_contracts::cloud::ApiRequest;
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Extensible composer banner descriptor persisted inside
/// `projects.appearance.banner`. Preserves unknown keys round-trip so newer
/// clients can introduce new banner styles without breaking older builds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectAppearanceBanner {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, Value>,
}

fn default_appearance_version() -> u32 {
    1
}

/// Extensible visual identity persisted on a Cloud Machine (`projects.appearance`).
/// Preserves unknown future keys in `extra` across read-modify-write cycles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectAppearance {
    #[serde(default = "default_appearance_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<ProjectAppearanceBanner>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, Value>,
}

impl Default for ProjectAppearance {
    fn default() -> Self {
        Self {
            version: default_appearance_version(),
            shape: None,
            color: None,
            banner: None,
            extra: serde_json::Map::new(),
        }
    }
}

/// Formats a 24-bit RGB integer as canonical `#RRGGBB` uppercase hex.
pub fn format_hex_color(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

/// Parses a `#RRGGBB` hex color string into a 24-bit RGB integer.
pub fn parse_hex_color(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Stable cross-device deterministic 64-bit seed derived from `project_id`,
/// used as a fallback appearance for legacy projects without `projects.appearance`.
pub fn deterministic_appearance_seed(project_id: &str) -> [u8; 8] {
    let digest = blake3::hash(project_id.as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest.as_bytes()[..8]);
    out
}

/// `UpdateCloudProjectInput`: only the settings being changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectUpdate {
    pub name: Option<String>,
    /// `Some(None)` clears the description.
    pub description: Option<Option<String>>,
    /// `org` or `private`.
    pub visibility: Option<&'static str>,
    pub bound_git_branch: Option<String>,
    pub appearance: Option<ProjectAppearance>,
}
impl ProjectUpdate {
    fn payload(self) -> Result<Value> {
        let mut payload = serde_json::Map::new();
        if let Some(name) = self.name {
            let name = name.trim();
            if name.is_empty() {
                return Err(Error::Invalid("name"));
            }
            payload.insert("name".into(), name.into());
        }
        if let Some(description) = self.description {
            payload.insert("description".into(), description.into());
        }
        if let Some(branch) = self.bound_git_branch {
            let branch = branch.trim();
            if branch.is_empty() {
                return Err(Error::Invalid("branch"));
            }
            payload.insert("bound_git_branch".into(), branch.into());
        }
        if let Some(visibility) = self.visibility {
            payload.insert("visibility".into(), visibility.into());
        }
        if let Some(appearance) = self.appearance {
            let encoded =
                serde_json::to_value(appearance).map_err(|_| Error::Invalid("appearance"))?;
            payload.insert("appearance".into(), encoded);
        }
        if payload.is_empty() {
            return Err(Error::Invalid("update"));
        }
        Ok(Value::Object(payload))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Project {
    pub id: String,
    #[serde(default)]
    pub org_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub bound_git_branch: Option<String>,
    #[serde(default)]
    pub appearance: Option<ProjectAppearance>,
}
impl Project {
    pub fn can(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}
/// `DesktopCloudTreeEntry`: one top-level entry returned by `/content/{id}/ls`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct TreeEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub kind: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, Default, Deserialize)]
struct TreeListing {
    #[serde(default)]
    entries: Vec<TreeEntry>,
}

impl Client {
    pub fn project(&self, id: &str) -> Result<Project> {
        let project: Project = decode(
            self.send(
                Method::GET,
                format!("/projects/{}", segment(id)?),
                None,
                None,
            )?,
            "project",
        )?;
        if project.id != id {
            return Err(Error::Invalid("project"));
        }
        Ok(project)
    }
    /// `createCloudProject`: an empty Cloud project named `name` in the
    /// space `org`. `operation` is the creation's idempotency key, the same
    /// for every retry of one intent.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn create_project(&self, name: &str, org: &str, operation: &str) -> Result<Project> {
        self.create_project_with_appearance(name, org, operation, None)
    }

    /// Creates a Cloud project with an optional persisted `appearance`.
    /// Gracefully retries without `appearance` if an older server rejects the
    /// field with HTTP 422.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn create_project_with_appearance(
        &self,
        name: &str,
        org: &str,
        operation: &str,
        appearance: Option<&ProjectAppearance>,
    ) -> Result<Project> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("name"));
        }
        let org_id = segment(org)?;
        let mut payload = serde_json::Map::new();
        payload.insert("name".into(), name.into());
        payload.insert("org_id".into(), org_id.into());
        if let Some(app) = appearance {
            let encoded = serde_json::to_value(app).map_err(|_| Error::Invalid("appearance"))?;
            payload.insert("appearance".into(), encoded);
        }
        let first = self.send(
            Method::POST,
            "/projects/".into(),
            Some(Value::Object(payload)),
            Some(operation.to_owned()),
        );
        let response = match first {
            Err(Error::Status(422)) if appearance.is_some() => {
                let fallback = json!({ "name": name, "org_id": org_id });
                self.send(
                    Method::POST,
                    "/projects/".into(),
                    Some(fallback),
                    Some(operation.to_owned()),
                )?
            }
            other => other?,
        };
        let row = unwrap(response);
        let identity =
            super::catalog::CloudComputerRef::read(&row).ok_or(Error::Invalid("computer"))?;
        if identity
            .owner
            .is_some_and(|actual| actual != super::catalog::OrganizationId(org_id))
        {
            return Err(Error::Invalid("computer owner"));
        }
        serde_json::from_value(row).map_err(|_| Error::Invalid("project"))
    }
    /// `PUT /projects/{id}/workbench/sandbox`: the signed-in person's
    /// choices for their Cloud Computer in this project. `desktop` picks the
    /// Profile of the next computer, so a new project sends it before it
    /// first opens.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn update_project_sandbox(
        &self,
        id: &str,
        patch: &SandboxSettings,
    ) -> Result<CloudSandbox> {
        let path = format!("/projects/{}/workbench/sandbox", segment(id)?);
        let body = sandbox::settings_body(patch).ok_or(Error::Invalid("sandbox"))?;
        let value = self.send(Method::PUT, path, Some(body), None)?;
        Ok(sandbox::read_sandbox(&unwrap(value)))
    }
    /// `updateCloudProject`: `PUT /projects/{id}` with the fields given and
    /// nothing else. A name or branch is trimmed and may not be empty.
    pub(crate) fn update_project(&self, id: &str, update: ProjectUpdate) -> Result<Project> {
        let path = format!("/projects/{}", segment(id)?);
        let body = update.payload()?;
        let project: Project = decode(self.send(Method::PUT, path, Some(body), None)?, "project")?;
        if project.id != id {
            return Err(Error::Invalid("project"));
        }
        Ok(project)
    }
    pub(crate) fn project_members(&self, project_id: &str) -> Result<Vec<Member>> {
        decode(
            self.send(
                Method::GET,
                format!("/projects/{}/members", segment(project_id)?),
                None,
                None,
            )?,
            "members",
        )
    }

    pub(crate) fn remove_project_member(&self, project_id: &str, user_id: &str) -> Result<()> {
        let path = format!(
            "/projects/{}/members/{}",
            segment(project_id)?,
            segment(user_id)?
        );
        self.send(Method::DELETE, path, None, None)?;
        Ok(())
    }

    /// `addCloudProjectMember`: `POST /projects/{id}/members` adds an existing
    /// teammate to a private Cloud Computer (`role`: `"admin" | "editor" | "viewer"`).
    pub(crate) fn add_project_member(
        &self,
        project_id: &str,
        user_id: &str,
        role: &str,
    ) -> Result<()> {
        let path = format!("/projects/{}/members", segment(project_id)?);
        self.send(
            Method::POST,
            path,
            Some(json!({ "user_id": segment(user_id)?, "role": role })),
            None,
        )
        .map(|_| ())
    }
    /// `deleteCloudProject`: access ends when the server accepts this; it
    /// removes the stored objects afterwards.
    pub(crate) fn delete_project(&self, id: &str) -> Result<()> {
        let path = format!("/projects/{}", segment(id)?);
        let receipt = unwrap(self.send(Method::DELETE, path, None, None)?);
        // Older servers return an empty success. When a cleanup job is
        // returned, only an accepted job for this project can remove its row.
        if receipt.is_null()
            || (receipt["project_id"].as_str() == Some(id)
                && matches!(
                    receipt["status"].as_str(),
                    Some("pending" | "running" | "completed")
                ))
        {
            Ok(())
        } else {
            Err(Error::Unknown)
        }
    }
    /// `listCloudRoot`: top-level entries of a Cloud project (`/content/{id}/ls?path=`)
    /// without reading file contents.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn list_root_entries(&self, id: &str) -> Result<Vec<TreeEntry>> {
        let listing: TreeListing = decode(
            self.transport().request(ApiRequest {
                method: Method::GET,
                path: format!("/content/{}/ls", segment(id)?),
                query: vec![("path".into(), String::new())],
                body: None,
                idempotency_key: None,
            })?,
            "cloud tree",
        )?;
        Ok(listing.entries)
    }
}
