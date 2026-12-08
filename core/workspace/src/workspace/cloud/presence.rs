//! Cloud Computer human collaborator presence client
//! (`GET / POST /projects/{id}/workbench/presence`).
//!
//! Strictly tracks Space human members viewing or running Agents on a hosted
//! project — separate from external Agent grants (`workspace::cloud::agents`).
use super::livery::{LiveryStarMember, member_avatar_color, member_avatar_initial};
use super::services::{self, Error, Result, Transport};
use crate::cloud::auth::model::ApiRequest;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// One human Space member in the Cloud Computer presence snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct WorkbenchMemberPresence {
    pub user_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub here: bool,
    #[serde(default)]
    pub working: bool,
    #[serde(default)]
    pub active_agent: Option<String>,
    #[serde(default)]
    pub doing: Option<String>,
    #[serde(default)]
    pub active_path: Option<String>,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}

impl WorkbenchMemberPresence {
    pub fn label(&self) -> &str {
        self.display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.email
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or(&self.user_id)
    }

    pub fn initial(&self) -> String {
        member_avatar_initial(self.display_name.as_deref(), self.email.as_deref())
    }

    pub fn avatar_rgb(&self) -> [u8; 3] {
        member_avatar_color(&self.user_id)
    }

    pub fn to_star(&self) -> LiveryStarMember {
        LiveryStarMember {
            id: self.user_id.clone(),
            here: self.here,
            working: self.working,
        }
    }
}

/// Snapshot returned by `/projects/{id}/workbench/presence`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct WorkbenchPresenceSnapshot {
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub org_id: Option<String>,
    #[serde(default)]
    pub members: Vec<WorkbenchMemberPresence>,
    #[serde(default)]
    pub activity_buckets: Vec<f32>,
    #[serde(default)]
    pub active_runs: u32,
}

#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}

impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }

    pub fn get(&self, project_id: &str) -> Result<WorkbenchPresenceSnapshot> {
        let path = format!(
            "/projects/{}/workbench/presence",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: vec![],
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "workbench presence")
    }

    pub fn heartbeat(
        &self,
        project_id: &str,
        active_path: Option<&str>,
        leaving: bool,
    ) -> Result<WorkbenchPresenceSnapshot> {
        let path = format!(
            "/projects/{}/workbench/presence",
            services::segment(project_id)?
        );
        let mut body = serde_json::Map::new();
        if let Some(active) = active_path {
            body.insert("active_path".into(), Value::String(active.to_owned()));
        }
        if leaving {
            body.insert("leaving".into(), Value::Bool(true));
        }
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: vec![],
            body: Some(Value::Object(body)),
            idempotency_key: None,
        })?;
        services::decode(value, "workbench presence")
    }

    /// Graceful fallback when the backend predates `/workbench/presence` (404/405).
    pub fn is_route_missing(error: &Error) -> bool {
        matches!(error, Error::Status(404 | 405))
    }
}

/// Build an immediate online self-presence entry from the signed-in account so
/// Cloud banners and headers render the user's avatar on Frame 0 without waiting
/// for compute boot or the first `/workbench/presence` heartbeat round-trip.
pub fn self_member(
    user_id: &str,
    display_name: Option<&str>,
    email: Option<&str>,
) -> WorkbenchMemberPresence {
    WorkbenchMemberPresence {
        user_id: user_id.to_owned(),
        display_name: display_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        email: email
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        avatar_url: None,
        role: "owner".into(),
        here: true,
        working: false,
        active_agent: None,
        doing: None,
        active_path: None,
        last_seen_at: None,
    }
}

/// Build a fallback snapshot from `Organization` members + signed-in user identity.
pub fn fallback_snapshot(
    project_id: &str,
    org_id: Option<&str>,
    org_members: Vec<services::Member>,
    current_user_id: &str,
    current_email: Option<&str>,
) -> WorkbenchPresenceSnapshot {
    fallback_snapshot_with_name(
        project_id,
        org_id,
        org_members,
        current_user_id,
        None,
        current_email,
    )
}

/// Like [`fallback_snapshot`], preserving a previously known `current_display_name`
/// so the user's avatar initial never jumps between Frame 0 and the live heartbeat.
pub fn fallback_snapshot_with_name(
    project_id: &str,
    org_id: Option<&str>,
    org_members: Vec<services::Member>,
    current_user_id: &str,
    current_display_name: Option<&str>,
    current_email: Option<&str>,
) -> WorkbenchPresenceSnapshot {
    let mut members: Vec<WorkbenchMemberPresence> = org_members
        .into_iter()
        .map(|m| {
            let is_me = m.user_id == current_user_id;
            WorkbenchMemberPresence {
                user_id: m.user_id,
                display_name: m.display_name.or_else(|| {
                    is_me
                        .then_some(current_display_name)
                        .flatten()
                        .map(str::to_owned)
                }),
                email: m.email,
                avatar_url: None,
                role: m.role,
                here: is_me,
                working: false,
                active_agent: None,
                doing: None,
                active_path: None,
                last_seen_at: None,
            }
        })
        .collect();
    if !members.iter().any(|m| m.user_id == current_user_id) && !current_user_id.is_empty() {
        members.insert(
            0,
            self_member(current_user_id, current_display_name, current_email),
        );
    }
    members.sort_by(|a, b| {
        b.here
            .cmp(&a.here)
            .then_with(|| (b.user_id == current_user_id).cmp(&(a.user_id == current_user_id)))
            .then_with(|| a.label().to_lowercase().cmp(&b.label().to_lowercase()))
    });
    let _ = json!({}); // keep serde_json import meaningful if expanded
    WorkbenchPresenceSnapshot {
        project_id: project_id.to_owned(),
        org_id: org_id.map(str::to_owned),
        members,
        activity_buckets: Vec::new(),
        active_runs: 0,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::sync::Mutex;

    struct Recorded(Mutex<Vec<ApiRequest>>, Value);
    impl Transport for Recorded {
        fn request(&self, request: ApiRequest) -> Result<Value> {
            self.0.lock().unwrap().push(request);
            Ok(self.1.clone())
        }
    }

    #[test]
    fn heartbeat_posts_path_and_decodes_snapshot() {
        let transport = Arc::new(Recorded(
            Default::default(),
            json!({
                "project_id": "proj-1",
                "org_id": "org-1",
                "members": [
                    {
                        "user_id": "u-1",
                        "display_name": "Lina Chen",
                        "email": "lina@acme.test",
                        "role": "owner",
                        "here": true,
                        "working": true,
                        "doing": "Updating landing copy"
                    }
                ],
                "activity_buckets": [0.2, 0.6],
                "active_runs": 1
            }),
        ));
        let client = Client::new(transport.clone());
        let snap = client
            .heartbeat("proj-1", Some("docs/spec.md"), false)
            .unwrap();
        assert_eq!(snap.project_id, "proj-1");
        assert_eq!(snap.members.len(), 1);
        assert!(snap.members[0].working);
        assert_eq!(snap.members[0].label(), "Lina Chen");
        assert_eq!(snap.members[0].initial(), "L");
        let sent = transport.0.lock().unwrap();
        assert_eq!(sent[0].method, Method::POST);
        assert_eq!(sent[0].path, "/projects/proj-1/workbench/presence");
        assert_eq!(sent[0].body, Some(json!({"active_path": "docs/spec.md"})));
    }
}
