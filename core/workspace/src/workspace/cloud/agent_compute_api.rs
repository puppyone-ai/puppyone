//! Cloud computer status and wake API client.
//!
//! Each Space member's cloud computer exposes its lifecycle state and the
//! `host_device_id` its PuppyOne Host enrolled under (ADR-025). The apps use
//! this client only to read status and wake the computer; once running, all
//! Agent operations speak the Host protocol over the device gateway.

use super::services::{self, Error, Result, Transport};
use crate::cloud::auth::model::ApiRequest;
use reqwest::Method;
use serde::Deserialize;
use std::sync::Arc;

/// In-flight lifecycle operation metadata returned by `public_workbench`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentOperation {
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
    pub state: String,
    #[serde(default)]
    pub operation: Option<PersonalAgentOperation>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub workbench_kind: Option<String>,
    #[serde(default)]
    pub host_workbench_id: Option<String>,
    #[serde(default)]
    pub collaboration_mode: Option<String>,
    #[serde(default)]
    pub internet_access: bool,
    /// The PuppyOne Host the computer enrolled as its owner's device, once
    /// it has (ADR-025 decision A).
    #[serde(default)]
    pub host_device_id: Option<String>,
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

/// Persisted Host chat session metadata returned by
/// `GET /hosts/devices/{device_id}/chat-history/sessions` (step 17g, read-only,
/// never wakes a sleeping cloud computer).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct HostChatSessionRecord {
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct HostChatSessionsEnvelope {
    #[serde(default)]
    sessions: Vec<HostChatSessionRecord>,
}

/// One persisted append-only Host chat event returned by
/// `GET /hosts/devices/{device_id}/chat-history/sessions/{session_id}/events`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct HostChatEventRecord {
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
pub struct HostChatEventsPage {
    pub session: HostChatSessionRecord,
    #[serde(default)]
    pub events: Vec<HostChatEventRecord>,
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

    /// Graceful fallback when the server predates cloud computer status/open routes.
    pub fn is_route_missing(error: &Error) -> bool {
        matches!(error.status_code(), Some(404 | 405))
    }

    /// Best-effort hint channel. Never carries command text or authorization.
    pub fn mobile_push(&self, platform: &str, token: &str, approvals: bool, finished: bool) -> Result<()> {
        self.transport.request(ApiRequest {
            method: Method::PUT,
            path: "/hosts/mobile-push".into(),
            query: Vec::new(),
            body: Some(serde_json::json!({"platform":platform, "token":token, "approvals":approvals, "finished":finished})),
            idempotency_key: None,
        })?;
        Ok(())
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
        let env: PersonalAgentEnvelope = services::decode(value, "personal agent status")?;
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
        env.personal_agent
            .ok_or(Error::Invalid("personal agent open"))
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

    /// Lists non-deleted chat sessions persisted by `device_id`'s Host
    /// (`GET /hosts/devices/{device_id}/chat-history/sessions`) without waking
    /// a sleeping cloud computer.
    pub fn list_host_chat_sessions(
        &self,
        device_id: &str,
        limit: usize,
    ) -> Result<Vec<HostChatSessionRecord>> {
        self.host_chat_page(device_id, limit, 0)
    }

    pub fn host_chat_page(&self, device_id: &str, limit: usize, offset: usize) -> Result<Vec<HostChatSessionRecord>> {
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
        let env: HostChatSessionsEnvelope = services::decode(value, "host chat history sessions")?;
        Ok(env.sessions)
    }

    /// Reads ordered chat events strictly after `after` for one persisted
    /// session (`GET /hosts/devices/{device_id}/chat-history/sessions/{session_id}/events`)
    /// without waking a sleeping cloud computer.
    pub fn read_host_chat_events(
        &self,
        device_id: &str,
        session_id: &str,
        after: u64,
    ) -> Result<HostChatEventsPage> {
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
            let more = value.get("has_more").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let mut page: HostChatEventsPage = services::decode(value, "host chat history events")?;
            if page.session.id != session_id {
                return Err(Error::Invalid("host chat session"));
            }
            let mut last = cursor;
            for event in &page.events {
                if event.sequence <= last {
                    return Err(Error::Invalid("host chat history order"));
                }
                last = event.sequence;
            }
            events.append(&mut page.events);
            if !more {
                page.events = events;
                return Ok(page);
            }
            if last <= cursor { return Err(Error::Invalid("host chat history cursor")); }
            cursor = last;
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{collections::VecDeque, sync::Mutex};

    struct MockTransport {
        recorded: Mutex<Vec<ApiRequest>>,
        responses: Mutex<VecDeque<Result<Value>>>,
    }

    impl MockTransport {
        fn new(responses: Vec<Result<Value>>) -> Arc<Self> {
            Arc::new(Self {
                recorded: Mutex::new(Vec::new()),
                responses: Mutex::new(responses.into()),
            })
        }
    }

    impl Transport for MockTransport {
        fn request(&self, request: ApiRequest) -> Result<Value> {
            self.recorded.lock().unwrap().push(request);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(Error::Unavailable))
        }
    }

    #[test]
    fn status_and_open_wire_contracts_preserve_host_device_id() {
        let transport = MockTransport::new(vec![
            Ok(json!({
                "personal_agent": {
                    "id": "wb-alice",
                    "state": "running",
                    "profile": "personal_agent",
                    "workbench_kind": "personal_agent",
                    "host_workbench_id": "wb-host",
                    "collaboration_mode": "fly_host_export",
                    "internet_access": true,
                    "host_device_id": "dev-42"
                }
            })),
            Ok(json!({
                "personal_agent": {
                    "id": "wb-alice",
                    "state": "running",
                    "profile": "personal_agent",
                    "workbench_kind": "personal_agent",
                    "host_workbench_id": "wb-host",
                    "collaboration_mode": "fly_host_export",
                    "internet_access": true,
                    "host_device_id": "dev-42"
                }
            })),
        ]);

        let client = Client::new(transport.clone());

        let status = client.status("proj-1").unwrap().unwrap();
        assert!(status.is_running());
        assert_eq!(status.workbench_kind.as_deref(), Some("personal_agent"));
        assert!(status.internet_access);
        assert_eq!(status.host_device_id.as_deref(), Some("dev-42"));

        let opened = client.open("proj-1").unwrap();
        assert_eq!(opened.id, "wb-alice");
        assert_eq!(opened.host_device_id.as_deref(), Some("dev-42"));

        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].method, Method::GET);
        assert_eq!(reqs[0].path, "/projects/proj-1/workbench/personal-agent");
        assert_eq!(reqs[1].method, Method::POST);
        assert_eq!(
            reqs[1].path,
            "/projects/proj-1/workbench/personal-agent/open"
        );
    }

    #[test]
    fn rejects_path_traversal() {
        let transport = MockTransport::new(vec![]);
        let client = Client::new(transport);
        assert!(matches!(client.status("../etc"), Err(Error::Invalid(_))));
        assert!(matches!(client.open("../etc"), Err(Error::Invalid(_))));
        assert!(matches!(client.catalog("../etc"), Err(Error::Invalid(_))));
    }

    #[test]
    fn catalog_reads_pinned_cli_entries_and_normalizes_aliases() {
        let transport = MockTransport::new(vec![Ok(json!({
            "schema_version": 1,
            "agents": [
                {"id": "codex", "name": "Codex", "tier": 1, "auth_methods": ["device_code"]},
                {"id": "claude", "name": "Claude Code", "tier": 1},
                {"id": "copilot", "name": "GitHub Copilot", "tier": 2}
            ]
        }))]);
        let client = Client::new(transport.clone());
        let agents = client.catalog("proj-1").unwrap();
        assert_eq!(agents.len(), 3);
        assert_eq!(agents[0].id, "codex");
        assert_eq!(agents[0].name, "Codex");
        assert_eq!(agents[0].auth_methods, vec!["device_code"]);
        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, Method::GET);
        assert_eq!(reqs[0].path, "/projects/proj-1/agent-compute/catalog");
    }

    #[test]
    fn history_pages_are_atomic_and_cannot_repeat_a_cursor_or_switch_sessions() {
        let first = json!({"session":{"id":"s"},"events":[{"sequence":3}],"has_more":true});
        let last = json!({"session":{"id":"s"},"events":[{"sequence":4}],"last_sequence":4});
        let client = Client::new(MockTransport::new(vec![Ok(first.clone()), Ok(last)]));
        let page = client.read_host_chat_events("d", "s", 2).unwrap();
        assert_eq!(page.events.iter().map(|e| e.sequence).collect::<Vec<_>>(), [3, 4]);
        for invalid in [
            first.clone(),
            json!({"session":{"id":"s"},"events":[],"has_more":true}),
            json!({"session":{"id":"other"},"events":[{"sequence":4}]}),
        ] {
            let client = Client::new(MockTransport::new(vec![Ok(first.clone()), Ok(invalid)]));
            assert!(client.read_host_chat_events("d", "s", 2).is_err());
        }
    }

    #[test]
    fn list_host_chat_sessions_and_read_events_use_owner_readonly_history_routes() {
        let transport = MockTransport::new(vec![
            Ok(json!({
                "sessions": [{
                    "id": "sess-1",
                    "workspace_root": "/workspace",
                    "provider_id": "codex",
                    "title": "Fix sleeping history",
                    "last_state": "completed",
                    "last_sequence": 4,
                    "created_at": "2026-12-11T00:00:00Z",
                    "updated_at": "2026-12-11T00:05:00Z",
                    "archived_at": null
                }]
            })),
            Ok(json!({
                "session": {
                    "id": "sess-1",
                    "workspace_root": "/workspace",
                    "provider_id": "codex",
                    "title": "Fix sleeping history",
                    "last_state": "completed",
                    "last_sequence": 4,
                    "created_at": "2026-12-11T00:00:00Z",
                    "updated_at": "2026-12-11T00:05:00Z"
                },
                "events": [
                    {
                        "sequence": 3,
                        "schema_version": 1,
                        "kind": "assistant.completed",
                        "turn_id": "turn-1",
                        "item_id": "asst-1",
                        "emitted_at": "2026-12-11T00:04:00Z",
                        "envelope": {
                            "type": "assistant.completed",
                            "turnId": "turn-1",
                            "payload": {"text": "Done without waking"}
                        }
                    }
                ],
                "last_sequence": 4
            })),
        ]);
        let client = Client::new(transport.clone());

        let sessions = client.list_host_chat_sessions("dev-1", 25).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "sess-1");
        assert_eq!(sessions[0].provider_id, "codex");
        assert_eq!(sessions[0].title.as_deref(), Some("Fix sleeping history"));
        assert_eq!(sessions[0].last_sequence, 4);

        let page = client.read_host_chat_events("dev-1", "sess-1", 2).unwrap();
        assert_eq!(page.session.id, "sess-1");
        assert_eq!(page.last_sequence, 4);
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0].sequence, 3);
        assert_eq!(page.events[0].kind, "assistant.completed");

        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs[0].method, Method::GET);
        assert_eq!(reqs[0].path, "/hosts/devices/dev-1/chat-history/sessions");
        assert_eq!(reqs[0].query, vec![("limit".into(), "25".into())]);
        assert_eq!(reqs[1].method, Method::GET);
        assert_eq!(
            reqs[1].path,
            "/hosts/devices/dev-1/chat-history/sessions/sess-1/events"
        );
        assert_eq!(reqs[1].query, vec![("after".into(), "2".into()), ("limit".into(), "500".into())]);

        assert!(matches!(
            client.list_host_chat_sessions("../bad", 10),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            client.read_host_chat_events("dev-1", "../bad", 0),
            Err(Error::Invalid(_))
        ));
    }
}
