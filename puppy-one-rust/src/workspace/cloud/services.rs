//! The account's Project and space requests (`lib/cloudApi.ts`): renaming,
//! deleting and creating Cloud projects, and the spaces they live in. Every
//! response is held to the Project asked for; a creation carries its
//! operation's idempotency key, so a retried one is made once.
use super::sandbox::{self, CloudSandbox, SandboxSettings};
use crate::cloud::auth::{
    self as auth, Broker, Cancellation,
    model::{ApiRequest, Binding},
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The server answered with this status.
    Status(u16),
    /// A server failure or Personal Agent / Workbench refusal carrying reviewed
    /// structured diagnostics (`code`, `stage`, `retryable`, `X-Request-Id`).
    Detailed {
        status: u16,
        code: Option<&'static str>,
        stage: Option<&'static str>,
        retryable: Option<bool>,
        request_id: Option<auth::model::RequestId>,
    },
    /// A mutation's outcome is unknown; never repeated automatically.
    Unknown,
    /// The response broke the contract.
    Invalid(&'static str),
    Unavailable,
    /// Hosted subscriptions are switched off: readings stay, selling stops.
    BillingDisabled,
    /// The selected organization/space reached its `projects.max` plan limit.
    ProjectLimitReached,
}
impl Error {
    pub fn status_code(&self) -> Option<u16> {
        match self {
            Self::Status(s) | Self::Detailed { status: s, .. } => Some(*s),
            _ => None,
        }
    }

    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Detailed { code, .. } => *code,
            _ => None,
        }
    }

    pub fn stage(&self) -> Option<&'static str> {
        match self {
            Self::Detailed { stage, .. } => *stage,
            _ => None,
        }
    }

    pub fn retryable(&self) -> Option<bool> {
        match self {
            Self::Detailed { retryable, .. } => *retryable,
            _ => None,
        }
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Detailed { request_id, .. } => request_id.as_ref().map(|id| id.as_str()),
            _ => None,
        }
    }

    pub(crate) fn from_auth(error: auth::Error) -> Self {
        match error {
            auth::Error::Response(404, Some(auth::BILLING_DISABLED), _) => Self::BillingDisabled,
            auth::Error::Response(403, Some(auth::PROJECT_LIMIT_EXCEEDED), _) => {
                Self::ProjectLimitReached
            }
            auth::Error::Response(s, reason, diag)
                if s >= 500
                    || matches!(s, 408 | 429)
                    || reason.is_some_and(|r| {
                        r.starts_with("personal_agent_")
                            || r.starts_with("workbench_")
                            || r.starts_with("chat_app_")
                    }) =>
            {
                let stage = diag.stage.map(|st| st.as_str());
                if reason.is_some()
                    || stage.is_some()
                    || diag.retryable.is_some()
                    || diag.request_id.is_some()
                {
                    Self::Detailed {
                        status: s,
                        code: reason,
                        stage,
                        retryable: diag.retryable,
                        request_id: diag.request_id,
                    }
                } else {
                    Self::Status(s)
                }
            }
            auth::Error::Http(s) | auth::Error::Service(s, _) | auth::Error::Response(s, _, _) => {
                Self::Status(s)
            }
            auth::Error::InvalidCredentials => Self::Status(401),
            auth::Error::OutcomeUnknown => Self::Unknown,
            _ => Self::Unavailable,
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

pub trait Transport: Send + Sync {
    fn request(&self, request: ApiRequest) -> Result<Value>;
}
pub struct BrokerTransport {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub cancel: Cancellation,
}
impl Transport for BrokerTransport {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(Error::from_auth)
    }
}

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
            let encoded = serde_json::to_value(appearance)
                .map_err(|_| Error::Invalid("appearance"))?;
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
/// `DesktopCloudOrganization`: a space. `is_default`, `role`,
/// `can_manage_space`, `can_create_projects` and `billing_plan_id` are
/// absent on older deployments; the account's own space is never inferred
/// from a name.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Organization {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_default: Option<bool>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub can_manage_space: Option<bool>,
    #[serde(default)]
    pub can_create_projects: Option<bool>,
    /// The plan billing published for this space.
    #[serde(default)]
    pub billing_plan_id: Option<String>,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub seat_limit: u64,
    #[serde(default)]
    pub livery_family: Option<String>,
    #[serde(default)]
    pub livery_seed: Option<u32>,
}

/// `DesktopCloudTreeEntry`: one top-level entry returned by `/content/{id}/ls`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct TreeEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct TreeListing {
    #[serde(default)]
    entries: Vec<TreeEntry>,
}

/// `CreateTeamDialog`'s and `SpaceSettings`' name limit.
pub const SPACE_NAME_MAX: usize = 80;
/// `DesktopCloudOrgMember`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Member {
    pub user_id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// `owner`, `member`, `viewer` or a role this client does not know.
    pub role: String,
}
impl Member {
    /// `display_name || email || user_id`.
    pub fn label(&self) -> &str {
        [self.display_name.as_deref(), self.email.as_deref()]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or(&self.user_id)
    }
}
/// The two roles an owner gives: a paid seat or a free viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberRole {
    #[default]
    Viewer,
    Member,
}
impl MemberRole {
    pub fn key(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Member => "member",
        }
    }
}

/// `{code, data}` yields `data`.
pub(super) fn unwrap(value: Value) -> Value {
    match value {
        Value::Object(mut map) if map.contains_key("data") => {
            map.remove("data").unwrap_or(Value::Null)
        }
        value => value,
    }
}
pub(super) fn decode<T: serde::de::DeserializeOwned>(
    value: Value,
    what: &'static str,
) -> Result<T> {
    serde_json::from_value(unwrap(value)).map_err(|_| Error::Invalid(what))
}
/// A path segment: nothing that would need escaping reaches a request.
pub(super) fn segment(id: &str) -> Result<&str> {
    if !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(id)
    } else {
        Err(Error::Invalid("identifier"))
    }
}
/// Requests for the account's Projects and spaces.
#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}
impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }
    pub fn transport(&self) -> Arc<dyn Transport> {
        self.transport.clone()
    }
    fn send(
        &self,
        method: Method,
        path: String,
        body: Option<Value>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        self.transport.request(ApiRequest {
            method,
            path,
            query: vec![],
            body,
            idempotency_key,
        })
    }
    fn get(&self, path: String) -> Result<Value> {
        self.send(Method::GET, path, None, None)
    }
    pub fn project(&self, id: &str) -> Result<Project> {
        let project: Project = decode(self.get(format!("/projects/{}", segment(id)?))?, "project")?;
        if project.id != id {
            return Err(Error::Invalid("project"));
        }
        Ok(project)
    }
    /// `createCloudProject`: an empty Cloud project named `name` in the
    /// space `org`. `operation` is the creation's idempotency key, the same
    /// for every retry of one intent.
    pub fn create_project(&self, name: &str, org: &str, operation: &str) -> Result<Project> {
        self.create_project_with_appearance(name, org, operation, None)
    }

    /// Creates a Cloud project with an optional persisted `appearance`.
    /// Gracefully retries without `appearance` if an older server rejects the
    /// field with HTTP 422.
    pub fn create_project_with_appearance(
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
            let encoded =
                serde_json::to_value(app).map_err(|_| Error::Invalid("appearance"))?;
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
        decode(response, "project")
    }
    /// `PUT /projects/{id}/workbench/sandbox`: the signed-in person's
    /// choices for their Cloud Computer in this project. `desktop` picks the
    /// Profile of the next computer, so a new project sends it before it
    /// first opens.
    pub fn update_project_sandbox(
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
    pub fn update_project(&self, id: &str, update: ProjectUpdate) -> Result<Project> {
        let path = format!("/projects/{}", segment(id)?);
        let body = update.payload()?;
        let project: Project = decode(self.send(Method::PUT, path, Some(body), None)?, "project")?;
        if project.id != id {
            return Err(Error::Invalid("project"));
        }
        Ok(project)
    }
    /// `addCloudProjectMember`: `POST /projects/{id}/members` adds an existing
    /// teammate to a private Cloud Computer (`role`: `"admin" | "editor" | "viewer"`).
    pub fn add_project_member(&self, project_id: &str, user_id: &str, role: &str) -> Result<()> {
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
    pub fn delete_project(&self, id: &str) -> Result<()> {
        let path = format!("/projects/{}", segment(id)?);
        self.send(Method::DELETE, path, None, None).map(|_| ())
    }
    /// `createCloudTeam`: a new space named `name`, starting on Free.
    pub fn create_space(&self, name: &str) -> Result<Organization> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > SPACE_NAME_MAX {
            return Err(Error::Invalid("name"));
        }
        decode(
            self.send(
                Method::POST,
                "/organizations/".into(),
                Some(json!({ "name": name })),
                None,
            )?,
            "space",
        )
    }
    /// `updateCloudSpace`: the space's name, by its owner.
    pub fn rename_space(&self, org: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > SPACE_NAME_MAX {
            return Err(Error::Invalid("name"));
        }
        let path = format!("/organizations/{}", segment(org)?);
        self.send(Method::PUT, path, Some(json!({ "name": name })), None)
            .map(|_| ())
    }
    /// `updateCloudSpaceLivery`: update a space's livery family and seed.
    pub fn update_space_livery(
        &self,
        org: &str,
        family: super::livery::LiveryFamily,
        seed: u32,
    ) -> Result<()> {
        let path = format!("/organizations/{}", segment(org)?);
        let safe_seed = seed % super::livery::LIVERY_SEED_MODULO;
        self.send(
            Method::PUT,
            path,
            Some(json!({
                "livery_family": family.key(),
                "livery_seed": safe_seed,
            })),
            None,
        )
        .map(|_| ())
    }
    /// `listCloudOrganizationMembers`.
    pub fn members(&self, org: &str) -> Result<Vec<Member>> {
        decode(
            self.get(format!("/organizations/{}/members", segment(org)?))?,
            "members",
        )
    }
    /// `inviteCloudSpaceMember`: the invitation link, when the server made one.
    pub fn invite(&self, org: &str, email: &str, role: MemberRole) -> Result<Option<String>> {
        let email = email.trim();
        if email.is_empty() {
            return Err(Error::Invalid("email"));
        }
        let path = format!("/organizations/{}/invite", segment(org)?);
        let value = unwrap(self.send(
            Method::POST,
            path,
            Some(json!({ "email": email, "role": role.key() })),
            None,
        )?);
        Ok(value["invite_url"].as_str().map(str::to_owned))
    }
    /// `updateCloudSpaceMemberRole`.
    pub fn set_member_role(&self, org: &str, user: &str, role: MemberRole) -> Result<()> {
        let path = format!(
            "/organizations/{}/members/{}/role",
            segment(org)?,
            segment(user)?
        );
        self.send(Method::PUT, path, Some(json!({ "role": role.key() })), None)
            .map(|_| ())
    }
    /// `removeCloudSpaceMember`.
    pub fn remove_member(&self, org: &str, user: &str) -> Result<()> {
        let path = format!(
            "/organizations/{}/members/{}",
            segment(org)?,
            segment(user)?
        );
        self.send(Method::DELETE, path, None, None).map(|_| ())
    }
    /// `transferCloudSpaceOwnership`.
    pub fn transfer_ownership(&self, org: &str, user: &str) -> Result<()> {
        let path = format!("/organizations/{}/ownership/transfer", segment(org)?);
        self.send(
            Method::POST,
            path,
            Some(json!({ "user_id": segment(user)? })),
            None,
        )
        .map(|_| ())
    }
    /// `listCloudRoot`: top-level entries of a Cloud project (`/content/{id}/ls?path=`)
    /// without reading file contents.
    pub fn list_root_entries(&self, id: &str) -> Result<Vec<TreeEntry>> {
        let listing: TreeListing = decode(
            self.transport.request(ApiRequest {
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

    /// `listCloudOrganizations`: the spaces this account belongs to.
    pub fn organizations(&self) -> Result<Vec<Organization>> {
        decode(self.get("/organizations/".into())?, "organizations")
    }
    /// `ensurePersonalCloudSpace`: deliberate provisioning of this account's
    /// own space; the server returns the same one on every call. Only a
    /// deployment without the route (404) is asked the older way, and its
    /// answer is the default space; authentication and network failures are
    /// never retried.
    pub fn ensure_default_space(&self) -> Result<Organization> {
        match self.send(Method::POST, "/auth/default-space".into(), None, None) {
            Ok(value) => decode(value, "default space"),
            Err(Error::Status(404)) => {
                let space: Organization = decode(
                    self.send(Method::POST, "/auth/personal-space".into(), None, None)?,
                    "default space",
                )?;
                Ok(Organization {
                    is_default: Some(true),
                    ..space
                })
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    struct Reply(Value);
    impl Transport for Reply {
        fn request(&self, _: ApiRequest) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    fn client(value: Value) -> Client {
        Client::new(Arc::new(Reply(value)))
    }

    #[test]
    fn identifiers_never_reach_a_path_unescaped() {
        assert!(client(json!({})).project("../x").is_err());
        assert!(
            client(json!({"id": "other", "name": "N"}))
                .project("p")
                .is_err()
        );
        assert!(client(json!({})).delete_project("a/b").is_err());
        assert!(client(json!({})).create_project("N", "o/x", "op").is_err());
    }

    struct Recorded(std::sync::Mutex<Vec<ApiRequest>>, Value);
    impl Transport for Recorded {
        fn request(&self, request: ApiRequest) -> Result<Value> {
            self.0.lock().unwrap().push(request);
            Ok(self.1.clone())
        }
    }

    #[test]
    fn a_project_is_updated_with_put_and_deleted_with_delete() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({"id": "p", "name": "Notes"}),
        ));
        let client = Client::new(transport.clone());
        let update = ProjectUpdate {
            name: Some("  Notes ".into()),
            description: Some(None),
            ..Default::default()
        };
        assert_eq!(client.update_project("p", update).unwrap().name, "Notes");
        client.delete_project("p").unwrap();
        let sent = transport.0.lock().unwrap();
        assert_eq!(sent[0].method, Method::PUT);
        assert_eq!(sent[0].path, "/projects/p");
        assert_eq!(
            sent[0].body,
            Some(json!({"name": "Notes", "description": null}))
        );
        assert_eq!(sent[1].method, Method::DELETE);
        assert_eq!(sent[1].path, "/projects/p");
        assert_eq!(sent[1].body, None);
    }

    /// `cloudApi.client.test.ts`: "updates native Project settings through
    /// the secure Cloud bridge" — every setting given, trimmed, in one PUT;
    /// an empty update or a blank name is refused before anything is sent.
    #[test]
    fn project_settings_are_trimmed_into_one_put_and_empty_ones_are_refused() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({"id": "p", "name": "Atlas", "visibility": "private"}),
        ));
        let client = Client::new(transport.clone());
        let update = ProjectUpdate {
            name: Some("  Atlas  ".into()),
            description: Some(None),
            bound_git_branch: Some("  main  ".into()),
            visibility: Some("private"),
            ..Default::default()
        };
        assert_eq!(client.update_project("p", update).unwrap().name, "Atlas");
        assert!(
            client
                .update_project("p", ProjectUpdate::default())
                .is_err()
        );
        let blank = ProjectUpdate {
            name: Some("  ".into()),
            ..Default::default()
        };
        assert!(client.update_project("p", blank).is_err());
        let sent = transport.0.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].method.as_str(), sent[0].path.as_str()),
            ("PUT", "/projects/p")
        );
        assert_eq!(
            sent[0].body,
            Some(
                json!({"name": "Atlas", "description": null, "bound_git_branch": "main",
                "visibility": "private"})
            )
        );
    }

    #[test]
    fn a_new_cloud_project_names_its_space_and_keeps_its_operation_key() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({"data": {"id": "p", "name": "Plan"}}),
        ));
        let client = Client::new(transport.clone());
        assert_eq!(
            client.create_project(" Plan ", "org-1", "op-1").unwrap().id,
            "p"
        );
        assert!(client.create_project("  ", "org-1", "op-1").is_err());
        let sent = transport.0.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, Method::POST);
        assert_eq!(sent[0].path, "/projects/");
        assert_eq!(
            sent[0].body,
            Some(json!({"name": "Plan", "org_id": "org-1"}))
        );
        assert_eq!(sent[0].idempotency_key.as_deref(), Some("op-1"));
    }

    #[test]
    fn a_cloud_computer_choice_is_put_on_the_projects_workbench() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({"code": 0, "data": {
                "profile": "desktop",
                "next_profile": "desktop",
                "settings": {"desktop": true},
                "features": [{"id": "screen_stream", "installed": true, "enabled": true, "transport": "vnc"}]
            }}),
        ));
        let client = Client::new(transport.clone());
        let desktop = SandboxSettings {
            desktop: Some(true),
            ..Default::default()
        };
        let sandbox = client.update_project_sandbox("p", &desktop).unwrap();
        assert!(sandbox.screen_present());
        assert_eq!(sandbox.settings.desktop, Some(true));
        assert!(client.update_project_sandbox("a/b", &desktop).is_err());
        assert!(
            client
                .update_project_sandbox("p", &SandboxSettings::default())
                .is_err()
        );
        let sent = transport.0.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, Method::PUT);
        assert_eq!(sent[0].path, "/projects/p/workbench/sandbox");
        assert_eq!(sent[0].body, Some(json!({"desktop": true})));
        assert_eq!(sent[0].idempotency_key, None);
    }

    /// `SpaceSettings`: every change names its space and member in the path
    /// and nothing else; names are trimmed and bounded.
    #[test]
    fn member_changes_are_shaped_as_the_product_sends_them() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({"invite_url": "https://puppyone.ai/invite/x"}),
        ));
        let client = Client::new(transport.clone());
        assert_eq!(
            client
                .invite("org-1", " a@b.co ", MemberRole::Member)
                .unwrap()
                .as_deref(),
            Some("https://puppyone.ai/invite/x")
        );
        client
            .set_member_role("org-1", "u-2", MemberRole::Viewer)
            .unwrap();
        client.remove_member("org-1", "u-2").unwrap();
        client.transfer_ownership("org-1", "u-2").unwrap();
        client.rename_space("org-1", " Design ").unwrap();
        let sent = transport.0.lock().unwrap();
        let shape: Vec<(String, String, Option<Value>)> = sent
            .iter()
            .map(|r| (r.method.to_string(), r.path.clone(), r.body.clone()))
            .collect();
        assert_eq!(
            shape,
            [
                (
                    "POST".into(),
                    "/organizations/org-1/invite".into(),
                    Some(json!({"email": "a@b.co", "role": "member"}))
                ),
                (
                    "PUT".into(),
                    "/organizations/org-1/members/u-2/role".into(),
                    Some(json!({"role": "viewer"}))
                ),
                (
                    "DELETE".into(),
                    "/organizations/org-1/members/u-2".into(),
                    None
                ),
                (
                    "POST".into(),
                    "/organizations/org-1/ownership/transfer".into(),
                    Some(json!({"user_id": "u-2"}))
                ),
                (
                    "PUT".into(),
                    "/organizations/org-1".into(),
                    Some(json!({"name": "Design"}))
                ),
            ]
        );
        assert!(client.rename_space("org-1", &"x".repeat(81)).is_err());
        assert!(client.create_space("  ").is_err());
        assert!(client.remove_member("org-1", "../x").is_err());
    }

    #[test]
    fn spaces_keep_what_the_server_says_and_nothing_more() {
        let orgs = client(json!([
            {"id": "a", "name": "Alex", "is_default": true, "role": "owner",
                "can_manage_space": true, "can_create_projects": true, "billing_plan_id": "team_v2"},
            {"id": "b", "name": "Design", "role": "viewer", "can_create_projects": false},
            {"id": "c", "name": "Old"}
        ]))
        .organizations()
        .unwrap();
        assert_eq!(orgs[0].is_default, Some(true));
        assert_eq!(orgs[0].role.as_deref(), Some("owner"));
        assert_eq!(orgs[0].can_manage_space, Some(true));
        assert_eq!(orgs[0].billing_plan_id.as_deref(), Some("team_v2"));
        assert_eq!(orgs[1].can_create_projects, Some(false));
        assert_eq!(orgs[1].is_default, None);
        assert_eq!(orgs[2].can_create_projects, None);
        assert_eq!(orgs[2].billing_plan_id, None);
    }

    #[test]
    fn personal_agent_response_diagnostics_survive_http_boundary_without_breaking_plain_403() {
        let body = json!({
            "code": 50000,
            "message": "Request failed",
            "data": {
                "code": "personal_agent_connection_unavailable",
                "stage": "remount_host_export",
                "retryable": true
            }
        });
        let diag = auth::model::Diagnostic::read(&body, Some("req_e2e_123"));
        let err = Error::from_auth(auth::Error::Response(
            503,
            crate::workspace::cloud::failure::personal_agent_code(
                "personal_agent_connection_unavailable",
            ),
            diag,
        ));
        assert_eq!(err.status_code(), Some(503));
        assert_eq!(err.code(), Some("personal_agent_connection_unavailable"));
        assert_eq!(err.stage(), Some("remount_host_export"));
        assert_eq!(err.retryable(), Some(true));
        assert_eq!(err.request_id(), Some("req_e2e_123"));

        // Plain 403 without personal_agent_* code stays Error::Status(403) for all existing callers.
        assert_eq!(Error::from_auth(auth::Error::Http(403)), Error::Status(403));

        // Arbitrary prose in stage is rejected.
        let bad = json!({"data": {"stage": "not valid prose!!"}});
        assert_eq!(auth::model::Diagnostic::read(&bad, None).stage, None);
    }

    #[test]
    fn project_appearance_round_trips_extensible_keys_and_falls_back_on_legacy_422() {
        let raw = json!({
            "version": 1,
            "shape": "macpro13",
            "color": "#5D7D9C",
            "banner": { "kind": "livery", "family": "camo", "seed": 445, "v2_glow": true },
            "sticker": "retro-84"
        });
        let parsed: ProjectAppearance = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(parsed.shape.as_deref(), Some("macpro13"));
        assert_eq!(parsed.color.as_deref(), Some("#5D7D9C"));
        assert_eq!(parsed.extra.get("sticker"), Some(&json!("retro-84")));
        assert_eq!(
            parsed
                .banner
                .as_ref()
                .and_then(|b| b.extra.get("v2_glow")),
            Some(&json!(true))
        );
        assert_eq!(serde_json::to_value(&parsed).unwrap(), raw);

        // `create_project_with_appearance` retries cleanly without `appearance` on legacy HTTP 422.
        struct FallbackTransport {
            seen_bodies: std::sync::Mutex<Vec<Option<Value>>>,
        }
        impl Transport for FallbackTransport {
            fn request(&self, request: ApiRequest) -> Result<Value> {
                let mut seen = self.seen_bodies.lock().unwrap();
                seen.push(request.body);
                if seen.len() == 1 {
                    return Err(Error::Status(422));
                }
                Ok(json!({"code": 0, "data": {"id": "p-1", "name": "Trash Can"}}))
            }
        }
        let transport = Arc::new(FallbackTransport {
            seen_bodies: std::sync::Mutex::new(Vec::new()),
        });
        let client = Client::new(transport.clone());
        let project = client
            .create_project_with_appearance("Trash Can", "org-1", "op-1", Some(&parsed))
            .unwrap();
        assert_eq!(project.id, "p-1");
        let calls = transport.seen_bodies.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].as_ref().unwrap().get("appearance").is_some());
        assert!(calls[1].as_ref().unwrap().get("appearance").is_none());
    }
}
