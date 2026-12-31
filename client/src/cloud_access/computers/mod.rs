//! Cloud computer status and wake API client.
//!
//! Each Space member's cloud computer exposes its lifecycle state and the
//! `host_device_id` its PuppyOne Server enrolled under (ADR-025). The apps use
//! this client only to read status and wake the computer; once running, all
//! Agent operations speak the Server protocol over the device gateway.

#[cfg(not(target_arch = "wasm32"))]
pub mod sandbox;
use super::services::{self, Error, Result, Transport};
use po_contracts::cloud::ApiRequest;
use http::Method;
use serde::Deserialize;
use std::sync::Arc;

/// In-flight lifecycle operation metadata returned by `public_workbench`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentOperation {
    #[serde(default)]
    pub deadline: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub retryable: bool,
}

/// Lifecycle metadata of the caller's cloud computer in one Project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentWorkbench {
    pub id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub generation: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub operation: Option<PersonalAgentOperation>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub workbench_kind: Option<String>,
    #[serde(default, rename = "host_workbench_id")]
    pub server_workbench_id: Option<String>,
    #[serde(default)]
    pub collaboration_mode: Option<String>,
    #[serde(default)]
    pub internet_access: bool,
    /// The PuppyOne Server the computer enrolled as its owner's device, once
    /// it has (ADR-025 decision A).
    #[serde(default, rename = "host_device_id")]
    pub server_device_id: Option<String>,
}

impl PersonalAgentWorkbench {
    pub fn is_running(&self) -> bool {
        self.state == "running" && !self.operation.as_ref().is_some_and(|op| op.pending)
    }

    pub fn operation_error(&self) -> Option<&str> {
        self.operation
            .as_ref()
            .and_then(|op| op.error.as_deref())
            .filter(|e| !e.trim().is_empty())
    }

    pub fn is_waking(&self) -> bool {
        if self.is_running() || self.operation_error().is_some() {
            return false;
        }
        if self.operation.as_ref().is_some_and(|op| op.pending) {
            return true;
        }
        matches!(
            self.state.as_str(),
            "allocating"
                | "resuming"
                | "pausing"
                | "starting"
                | "waking"
                | "creating"
                | "provisioning"
                | "pending"
                | "booting"
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct PersonalAgentEnvelope {
    #[serde(default)]
    personal_agent: Option<PersonalAgentWorkbench>,
}

/// One pinned CLI entry returned by `GET /projects/{project_id}/agent-compute/catalog`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CatalogAgent {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tier: u32,
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub binary: Option<String>,
    #[serde(default)]
    pub auth_methods: Vec<String>,
    #[serde(default)]
    pub modes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct CatalogEnvelope {
    #[serde(default)]
    agents: Vec<CatalogAgent>,
}

/// Persisted Server chat session metadata returned by
/// `GET /hosts/devices/{device_id}/chat-history/sessions` (step 17g, read-only,
/// never wakes a sleeping cloud computer).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ServerChatSessionRecord {
    pub id: String,
    #[serde(default)]
    pub workspace_root: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub last_state: Option<String>,
    #[serde(default)]
    pub last_sequence: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub archived_at: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct ServerChatSessionsEnvelope {
    #[serde(default)]
    sessions: Vec<ServerChatSessionRecord>,
}

/// One persisted append-only Server chat event returned by
/// `GET /hosts/devices/{device_id}/chat-history/sessions/{session_id}/events`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ServerChatEventRecord {
    #[serde(default)]
    pub sequence: u64,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub emitted_at: String,
    #[serde(default)]
    pub envelope: serde_json::Value,
}

/// Incremental page returned by
/// `GET /hosts/devices/{device_id}/chat-history/sessions/{session_id}/events?after=N`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ServerChatEventsPage {
    pub session: ServerChatSessionRecord,
    #[serde(default)]
    pub events: Vec<ServerChatEventRecord>,
    #[serde(default)]
    pub last_sequence: u64,
}

/// Typed client for `/projects/{project_id}/workbench/personal-agent` status and wake.
#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}

impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }

    /// An explicit personal Guest install uses the current account, never a
    /// project workbench or a computer tunnel credential. The code is sent
    /// directly to the installer and is not added to the computer registry.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn install_lima_guest(
        &self,
        lima: &dyn po_platform::platform::local_vm::Limactl,
        record: &po_platform::platform::local_vm::Record,
        binary: &std::path::Path,
        deployment: &str,
    ) -> Result<()> {
        use po_platform::platform::local_vm::{Engine, Status, install_guest_server};
        if record.engine != Engine::Lima || record.status != Status::Running
            || !record.desktop_ready || !binary.is_file()
        {
            return Err(Error::Invalid("local guest unavailable"));
        }
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path: format!("/hosts/guests/{}/enrollment", services::segment(&record.id)?),
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        let value = services::unwrap(value);
        let code = value.get("code").and_then(|code| code.as_str())
            .ok_or(Error::Invalid("local guest enrollment"))?;
        install_guest_server(lima, record, binary, deployment, code.as_bytes())
            .map_err(|_| Error::Invalid("local guest installation"))
    }

    /// Graceful fallback when the server predates cloud computer status/open routes.
    pub fn is_route_missing(error: &Error) -> bool {
        matches!(error.status_code(), Some(404 | 405))
    }

    /// Best-effort hint channel. Never carries command text or authorization.
    pub(crate) fn mobile_push(&self, signed_registration: serde_json::Value) -> Result<()> {
        self.transport.request(ApiRequest {
            method: Method::PUT,
            path: "/hosts/mobile-push".into(),
            query: Vec::new(),
            body: Some(signed_registration),
            idempotency_key: None,
        })?;
        Ok(())
    }

    /// A recent-session list cannot rule out a Slack conversation. Use the
    /// exact lookup before resuming a saved session on the cloud computer.
    pub fn is_slack_session(&self, project_id: &str, session_id: &str) -> Result<bool> {
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path: format!(
                "/projects/{}/chat-apps/sessions",
                services::segment(project_id)?
            ),
            query: vec![("session_id".into(), session_id.to_owned())],
            body: None,
            idempotency_key: None,
        })?;
        #[derive(serde::Deserialize)]
        struct Index {
            sessions: Vec<Link>,
        }
        #[derive(serde::Deserialize)]
        struct Link {
            session_id: String,
            platform: String,
        }
        let index: Index = services::decode(value, "chat origins")?;
        Ok(index.sessions.iter().any(|s| {
            s.session_id == session_id && s.platform == "slack"
        }))
    }

    /// Zero-allocation status of the caller's cloud computer in `project_id`.
    pub fn status(&self, project_id: &str) -> Result<Option<PersonalAgentWorkbench>> {
        let path = format!(
            "/projects/{}/workbench/personal-agent",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        let value = services::unwrap(value);
        if value.get("personal_agent").is_none() {
            return Err(Error::Invalid("personal agent status"));
        }
        let env: PersonalAgentEnvelope =
            serde_json::from_value(value).map_err(|_| Error::Invalid("personal agent status"))?;
        if env
            .personal_agent
            .as_ref()
            .and_then(|w| w.project_id.as_deref())
            .is_some_and(|id| id != project_id)
        {
            return Err(Error::Invalid("personal agent project"));
        }
        Ok(env.personal_agent)
    }

    /// Lazily provision or wake the caller's cloud computer mounted onto `/workspace/repo`.
    pub fn open(&self, project_id: &str) -> Result<PersonalAgentWorkbench> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/open",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        let env: PersonalAgentEnvelope = services::decode(value, "personal agent open")?;
        let row = env.personal_agent.ok_or(Error::Invalid("personal agent open"))?;
        if row.project_id.as_deref().is_some_and(|id| id != project_id) {
            return Err(Error::Invalid("personal agent project"));
        }
        Ok(row)
    }

    /// Reads the Cloud backend's pinned CLI catalog for `project_id`
    /// (`GET /projects/{project_id}/agent-compute/catalog`) without waking the
    /// cloud computer, normalizing aliases (e.g. `copilot` -> `github-copilot`)
    /// through the registered `ProviderSpec` table when loaded.
    pub fn catalog(&self, project_id: &str) -> Result<Vec<CatalogAgent>> {
        let path = format!(
            "/projects/{}/agent-compute/catalog",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        let env: CatalogEnvelope = services::decode(value, "agent compute catalog")?;
        Ok(env
            .agents
            .into_iter()
            .map(|mut entry| {
                entry.id =
                    po_contracts::agent::contract::provider_catalog::resolve_provider_id_or_keep(
                        &entry.id,
                    )
                    .to_string();
                entry
            })
            .collect())
    }

    /// Lists non-deleted chat sessions persisted by `device_id`'s Server
    /// (`GET /hosts/devices/{device_id}/chat-history/sessions`) without waking
    /// a sleeping cloud computer.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn list_server_chat_sessions(
        &self,
        device_id: &str,
        limit: usize,
    ) -> Result<Vec<ServerChatSessionRecord>> {
        self.server_chat_page(device_id, limit, 0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn server_chat_page(
        &self,
        device_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ServerChatSessionRecord>> {
        let mut query = vec![("limit".into(), limit.to_string())];
        if offset > 0 { query.push(("offset".into(), offset.to_string())); }
        let path = format!(
            "/hosts/devices/{}/chat-history/sessions",
            services::segment(device_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query,
            body: None,
            idempotency_key: None,
        })?;
        let env: ServerChatSessionsEnvelope =
            services::decode(value, "Server chat history sessions")?;
        Ok(env.sessions)
    }

    /// Reads ordered chat events strictly after `after` for one persisted
    /// session (`GET /hosts/devices/{device_id}/chat-history/sessions/{session_id}/events`)
    /// without waking a sleeping cloud computer.
    pub fn read_server_chat_events(
        &self,
        device_id: &str,
        session_id: &str,
        after: u64,
    ) -> Result<ServerChatEventsPage> {
        // The current endpoint returns the entire suffix. Also accept bounded
        // pages when advertised, but never expose a partial transcript.
        let mut cursor = after;
        let mut events = Vec::new();
        loop {
            let value = self.transport.request(ApiRequest {
                method: Method::GET,
                path: format!(
                    "/hosts/devices/{}/chat-history/sessions/{}/events",
                    services::segment(device_id)?,
                    services::segment(session_id)?
                ),
                query: vec![("after".into(), cursor.to_string()), ("limit".into(), "500".into())],
                body: None,
                idempotency_key: None,
            })?;
            let more = value
                .get("has_more")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let mut page: ServerChatEventsPage =
                services::decode(value, "Server chat history events")?;
            if page.session.id != session_id {
                return Err(Error::Invalid("Server chat session"));
            }
            let mut last = cursor;
            for event in &page.events {
                if event.sequence <= last {
                    return Err(Error::Invalid("Server chat history order"));
                }
                last = event.sequence;
            }
            events.append(&mut page.events);
            if !more {
                page.events = events;
                return Ok(page);
            }
            if last <= cursor {
                return Err(Error::Invalid("Server chat history cursor"));
            }
            cursor = last;
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/computers/mod.rs"]
mod unit_tests;
