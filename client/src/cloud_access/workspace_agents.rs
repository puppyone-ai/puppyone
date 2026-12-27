//! `share/agentLinks.ts` and `useWorkspaceAgents.resolveWorkspaceAgents`:
//! the Agents connected to a hosted workspace, the ones asking to join, and
//! the invites that let them in. An invite is made only when its prompt is
//! copied, so looking mints nothing; it lets one Agent in after the owner
//! allows it and is then spent, so there are no links to look after. Only
//! the owner may read or change any of it.
use super::services::{Error, Result, Transport, decode, segment};
use po_contracts::cloud::ApiRequest;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// An Agent works in bursts: a command, then a pause while it thinks, then
/// the next. "Running a command at this instant" would be false for much of
/// a busy task, so a recent command still counts.
const ACTIVE_GRACE_MS: i64 = 120_000;
/// Within this of a command an Agent is still at its commands; quiet longer
/// than this, but not past [`ACTIVE_GRACE_MS`], it is thinking.
const BUSY_GRACE_MS: i64 = 30_000;
/// How much of an invite's secret is shown; the rest is masked, as it is the
/// key to the project.
const SHOWN_SECRET: usize = 8;
/// The part of the link only copying makes, shown as what it is: not made.
pub const UNMADE: &str = "••••••";
/// Who a link lets in: an Agent its owner allows, or any Agent holding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Admission {
    SignIn,
    Link,
}
impl Admission {
    fn wire(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Link => "link",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ConnectedAgent {
    pub id: String,
    pub name: String,
    /// The picture the Agent chose from the server's list when it
    /// connected: a brand the Desktop draws, or "other". Absent when it
    /// chose nothing, and from servers that predate the choice.
    #[serde(default)]
    pub avatar: Option<String>,
    pub admission: Admission,
    pub grant_id: String,
    #[serde(default)]
    pub connected_at: String,
    #[serde(default)]
    pub expires_at: Option<String>,
}
/// An Agent that followed a sign-in link and waits for the owner.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AgentRequest {
    pub id: String,
    pub name: String,
    /// As on a connected Agent, so the owner sees it before allowing it.
    #[serde(default)]
    pub avatar: Option<String>,
    pub admission: Admission,
    pub requested_at: String,
    #[serde(default)]
    pub expires_at: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Link {
    pub id: String,
    pub admission: Admission,
    pub expires_at: String,
}
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Inventory {
    #[serde(default)]
    pub links: Vec<Link>,
    /// The deployment decides whether a link may admit without sign-in.
    #[serde(default)]
    pub open_links_enabled: bool,
    #[serde(default)]
    pub connections: Vec<ConnectedAgent>,
    /// Absent from servers that predate it.
    #[serde(default)]
    pub pending: Vec<AgentRequest>,
}
/// One connection to the workspace, kept open across the commands an Agent
/// runs over it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Session {
    pub grant_id: String,
    pub state: String,
    pub created_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
    pub lease_until: String,
    /// Commands running over it now. Absent from servers that predate it.
    #[serde(default)]
    pub commands_running: Option<u32>,
    /// When its last command started or ended; none before its first.
    #[serde(default)]
    pub last_command_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceAgent {
    pub agent: ConnectedAgent,
    /// At work: running commands, or between the commands of one task.
    pub active: bool,
    /// Running a command now, or one moments ago; at work but not busy, it
    /// is thinking.
    pub busy: bool,
    pub last_active_at: Option<String>,
    /// False when the sessions could not be read, which is not the same as
    /// there being none.
    pub activity_known: bool,
}

fn millis(iso: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|t| t.timestamp_millis())
}
/// `resolveWorkspaceAgents`: at work means running commands, not being
/// connected — one connection now stays open across many. A server that
/// does not report commands only says when a connection opened or closed,
/// which is all an older one can tell. A lapsed lease is a connection nobody
/// closed, not one in use.
pub fn resolve(
    connections: &[ConnectedAgent],
    sessions: Option<&[Session]>,
    now_ms: i64,
) -> Vec<WorkspaceAgent> {
    connections
        .iter()
        .map(|agent| {
            let Some(sessions) = sessions else {
                return WorkspaceAgent {
                    agent: agent.clone(),
                    active: false,
                    busy: false,
                    last_active_at: None,
                    activity_known: false,
                };
            };
            let mut last: Option<(i64, &str)> = None;
            let mut running = false;
            for session in sessions.iter().filter(|s| s.grant_id == agent.grant_id) {
                let reports_commands = session.commands_running.is_some();
                let at = if reports_commands {
                    session.last_command_at.as_deref()
                } else {
                    Some(session.closed_at.as_deref().unwrap_or(&session.created_at))
                };
                if let Some(at) = at
                    && let Some(ms) = millis(at)
                    && last.is_none_or(|(known, _)| ms > known)
                {
                    last = Some((ms, at));
                }
                let open = session.state != "closed"
                    && millis(&session.lease_until).is_some_and(|lease| lease > now_ms);
                if open && (!reports_commands || session.commands_running.unwrap_or(0) > 0) {
                    running = true;
                }
            }
            let quiet_for = last.map(|(ms, _)| now_ms - ms);
            WorkspaceAgent {
                agent: agent.clone(),
                active: running || quiet_for.is_some_and(|quiet| quiet < ACTIVE_GRACE_MS),
                busy: running || quiet_for.is_some_and(|quiet| quiet < BUSY_GRACE_MS),
                last_active_at: last.map(|(_, at)| at.to_owned()),
                activity_known: true,
            }
        })
        .collect()
}

/// `agentConnectMessage`: what the person pastes. It stays in English
/// because the Agent reads it, not the person.
pub fn connect_message(project_name: &str, url: &str) -> String {
    format!("Connect to my puppyone project \"{project_name}\" by following {url}")
}
/// `linkPreview`: where the link will point, so the prompt reads true up to
/// the part only copying makes.
pub fn link_preview(api: &str) -> String {
    url::Url::parse(api)
        .map(|url| format!("{}/agent/", url.origin().ascii_serialization()))
        .unwrap_or_default()
}
/// `maskSecret`: the link as shown, its last segment, the secret, keeping
/// only its start.
pub fn mask_secret(url: &str) -> String {
    let cut = url.rfind('/').map_or(0, |i| i + 1);
    let secret = &url[cut..];
    if secret.chars().count() > SHOWN_SECRET {
        let shown: String = secret.chars().take(SHOWN_SECRET).collect();
        format!("{}{shown}{UNMADE}", &url[..cut])
    } else {
        url.to_owned()
    }
}
/// `invitationSecret`: 32 random bytes.
fn invitation_secret() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("system randomness");
    format!("pai_{}", URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}
impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }
    fn send(&self, method: Method, path: String, body: Option<Value>) -> Result<Value> {
        self.transport.request(ApiRequest {
            method,
            path,
            query: vec![],
            body,
            idempotency_key: None,
        })
    }
    /// `createAgentLink`: the owner's workspace proves who may share; an
    /// admitted Agent gets a machine of its own.
    pub fn create_link(&self, project: &str, admission: Admission) -> Result<String> {
        let project = segment(project)?;
        let workbench = self.send(Method::GET, format!("/projects/{project}/workbench"), None)?;
        let workbench = super::services::unwrap(workbench);
        let Some(workbench) = workbench["workspace"]["id"].as_str() else {
            return Err(Error::Status(409));
        };
        let created = self.send(
            Method::POST,
            format!("/projects/{project}/agent-links"),
            Some(json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "secret": invitation_secret(),
                "workbench_id": workbench,
                "admission": admission.wire(),
            })),
        )?;
        super::services::unwrap(created)["agent_url"]
            .as_str()
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .map(str::to_owned)
            .ok_or(Error::Invalid("agent link"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn links(&self, project: &str) -> Result<Inventory> {
        let path = format!("/projects/{}/agent-links", segment(project)?);
        decode(self.send(Method::GET, path, None)?, "agent links")
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sessions(&self, project: &str) -> Result<Vec<Session>> {
        let path = format!("/projects/{}/access/sessions", segment(project)?);
        decode(self.send(Method::GET, path, None)?, "agent sessions")
    }
    /// `removeConnectedAgent`: its grant is revoked.
    pub fn remove(&self, project: &str, grant: &str) -> Result<()> {
        let path = format!(
            "/projects/{}/access/grants/{}",
            segment(project)?,
            segment(grant)?
        );
        self.send(Method::PATCH, path, Some(json!({"state": "revoked"})))
            .map(drop)
    }
    /// `decideAgentRequest`: allowing one ends the wait of others on its link.
    pub fn decide(&self, connection: &str, allow: bool) -> Result<()> {
        let path = format!("/agent-links/connections/{}/decision", segment(connection)?);
        let decision = if allow { "approve" } else { "reject" };
        self.send(Method::POST, path, Some(json!({"decision": decision})))
            .map(drop)
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/cloud_access/workspace_agents.rs"]
mod unit_tests;
