//! Cloud Agent Compute API client (`docs/architecture/19-cloud-workspace-and-agent-topology.md`).
//!
//! Each Space member owns an isolated per-user Agent Compute VM mounted onto
//! the Project Host's `/workspace/repo`. Personal OAuth credentials
//! (`~/.claude`, `~/.codex`, `~/.copilot`) live exclusively
//! inside that member's persistent `/home/node` and never touch PuppyOne's
//! database or another member's VM.

use super::services::{self, Error, Result, Transport};
use crate::cloud::auth::model::ApiRequest;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// Allowlisted BYO CLI agents managed inside a member's Personal Agent VM.
///
/// Thin enum shell over canonical [`po_contracts::agent::contract::provider_catalog::ProviderId`]
/// values (`"claude"`, `"codex"`, `"github-copilot"`).
///
/// On the wire Copilot stays `"copilot"`: the cloud's `AgentId` accepts only
/// `claude`, `codex` and `copilot` until its own provider registry ships.
/// Both spellings are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CliAgentId {
    #[serde(rename = "claude", alias = "claude-code", alias = "cloud-byo-claude")]
    Claude,
    #[serde(rename = "codex", alias = "cloud-byo-codex")]
    Codex,
    #[serde(
        rename = "copilot",
        alias = "github-copilot",
        alias = "cloud-byo-copilot"
    )]
    Copilot,
}

impl CliAgentId {
    /// The id the cloud API knows (URL paths, bodies, the agents it lists).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
        }
    }

    /// PuppyOne's own provider id, for ids that never leave this computer
    /// (picker installations, launcher rows, provider handles).
    pub const fn provider_id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "github-copilot",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = po_contracts::agent::contract::provider_catalog::resolve_provider_id(raw)
            .map(|id| id.0)
            .unwrap_or_else(|| raw.trim().to_ascii_lowercase());
        match normalized.as_str() {
            "claude" | "claude-code" | "cloud-byo-claude" => Some(Self::Claude),
            "codex" | "cloud-byo-codex" => Some(Self::Codex),
            "github-copilot" | "copilot" | "cloud-byo-copilot" => Some(Self::Copilot),
            _ => None,
        }
    }
}

/// Reasoning effort hint forwarded to BYO CLI invocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ReasoningEffort {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "minimal" => Some(Self::Minimal),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "xhigh" => Some(Self::Xhigh),
            "max" => Some(Self::Max),
            _ => None,
        }
    }
}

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

/// Single-use HMAC ticket authorizing one WebSocket NDJSON stream to the
/// caller's Personal Agent VM thin `execd` daemon.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentExecTicket {
    pub ticket: String,
    pub protocol: String,
    pub ticket_protocol_prefix: String,
    pub expires_at: i64,
}

impl PersonalAgentExecTicket {
    /// Returns the pair of `Sec-WebSocket-Protocol` entries required by the
    /// Control Plane (`puppyone.agent-exec.v1`, `puppyone.agent-exec.ticket.<ticket>`).
    pub fn subprotocols(&self) -> (String, String) {
        (
            self.protocol.clone(),
            format!("{}{}", self.ticket_protocol_prefix, self.ticket),
        )
    }
}

/// Lifecycle metadata of the caller's Personal BYO Agent VM in one Project.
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

/// Model capability descriptor returned by live CLI inspection (`inspect`)
/// or server fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliModel {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub reasoning: Vec<String>,
    #[serde(default)]
    pub default_reasoning: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub provider_id: Option<String>,
}

/// Non-secret account metadata returned by CLI discovery or live `inspect`
/// (e.g. `alice@example.com (Plus)`). Raw OAuth tokens never leave the VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAccountSummary {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub auth_method: Option<String>,
}

/// Supported OAuth login methods inside a member's Personal Agent VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudCliAuthMethod {
    Loopback,
    DeviceCode,
}

impl CloudCliAuthMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loopback => "loopback",
            Self::DeviceCode => "device_code",
        }
    }
}

/// Installed/auth status of one CLI inside the caller's Personal Agent VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct DiscoveredCloudCliAgent {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tier: u8,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installable: bool,
    #[serde(default)]
    pub binary_path: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub installed_version: Option<String>,
    #[serde(default)]
    pub wanted_version: Option<String>,
    #[serde(default)]
    pub needs_update: bool,
    /// `logged_in | needs_auth | expired | not_installed | unknown`.
    #[serde(default)]
    pub auth_state: String,
    #[serde(default)]
    pub auth_methods: Vec<String>,
    #[serde(default)]
    pub account: Option<CloudCliAccountSummary>,
    #[serde(default)]
    pub models: Vec<CloudCliModel>,
    #[serde(default)]
    pub modes: Vec<String>,
}

impl DiscoveredCloudCliAgent {
    pub fn is_logged_in(&self) -> bool {
        self.installed && self.auth_state == "logged_in"
    }

    pub fn is_expired(&self) -> bool {
        self.installed && self.auth_state == "expired"
    }

    pub fn is_auth_unknown(&self) -> bool {
        self.installed && self.auth_state == "unknown"
    }

    pub fn needs_auth(&self) -> bool {
        self.installed && matches!(self.auth_state.as_str(), "needs_auth" | "expired")
    }

    pub fn needs_version_update(&self) -> bool {
        self.installed
            && (self.needs_update
                || match (
                    self.installed_version.as_deref(),
                    self.wanted_version.as_deref(),
                ) {
                    (Some(installed), Some(wanted)) => !wanted.is_empty() && installed != wanted,
                    (None, Some(wanted)) => !wanted.is_empty(),
                    _ => false,
                })
    }

    pub fn supports_device_code(&self) -> bool {
        self.auth_methods.iter().any(|m| m == "device_code")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct DiscoverAgentsResponse {
    #[serde(default)]
    pub agents: Vec<DiscoveredCloudCliAgent>,
}

/// Headless PKCE or RFC 8628 device-code OAuth challenge initiated inside the
/// caller's Personal Agent VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAuthStart {
    pub session_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub auth_url: Option<String>,
    #[serde(default)]
    pub callback_port: Option<u16>,
    #[serde(default)]
    pub user_code: Option<String>,
    /// `loopback | device_code | code_paste`.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// Request body for `POST .../auth/callback`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CloudCliAuthCallbackRequest {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Result of completing OAuth inside the caller's Personal Agent VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAuthComplete {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub auth_state: String,
    #[serde(default)]
    pub account: Option<CloudCliAccountSummary>,
    #[serde(default)]
    pub exit_code: Option<i32>,
}

impl CloudCliAuthComplete {
    pub fn is_logged_in(&self) -> bool {
        self.status == "logged_in" || self.auth_state == "logged_in"
    }
}

/// Status response from `GET .../auth/status?session_id=...` for in-flight
/// device-code (or pending) OAuth sessions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAuthStatus {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub auth_state: String,
    #[serde(default)]
    pub auth_url: Option<String>,
    #[serde(default)]
    pub user_code: Option<String>,
    #[serde(default)]
    pub account: Option<CloudCliAccountSummary>,
    #[serde(default)]
    pub error: Option<String>,
}

impl CloudCliAuthStatus {
    pub fn is_pending(&self) -> bool {
        self.status == "pending"
    }

    pub fn is_logged_in(&self) -> bool {
        self.status == "logged_in" || self.auth_state == "logged_in"
    }
}

/// Result of signing out one CLI strictly inside the caller's Personal Agent VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAuthLogout {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub auth_state: String,
}

impl CloudCliAuthLogout {
    pub fn is_logged_out(&self) -> bool {
        self.status == "logged_out" || self.auth_state != "logged_in"
    }
}

/// Request body for executing one BYO CLI turn inside the caller's own VM.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PersonalAgentRunRequest {
    pub agent_id: CliAgentId,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// Execution output from one BYO CLI turn, tagged with `sender_user_id`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct PersonalAgentRunResult {
    pub run_id: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub stderr: Option<String>,
    #[serde(default)]
    pub events: Vec<Value>,
    /// Server-verified identity of the member whose Personal Agent VM ran the turn.
    #[serde(default)]
    pub sender_user_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentStopResult {
    pub run_id: String,
    #[serde(default)]
    pub stopped: bool,
}

fn default_session_version() -> u32 {
    1
}

fn default_session_next_seq() -> u64 {
    1
}

/// Lightweight metadata summary for one cloud-synced Personal BYO Agent session
/// (`GET /projects/{project_id}/agent-compute/sessions`). Uses string `cli` so
/// older clients gracefully ignore unknown future provider slugs without
/// failing deserialization of the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalAgentSessionSummaryWire {
    pub session_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub cli: String,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default)]
    pub provider_session_id: Option<String>,
    #[serde(default)]
    pub terminal_state: Option<String>,
}

/// Response body for `GET /projects/{project_id}/agent-compute/sessions`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PersonalAgentSessionList {
    #[serde(default)]
    pub sessions: Vec<PersonalAgentSessionSummaryWire>,
    #[serde(default)]
    pub deleted_session_ids: Vec<String>,
}

/// Full cloud-synced Personal BYO Agent session record
/// (`GET`/`PUT /projects/{project_id}/agent-compute/sessions/{session_id}`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonalAgentSessionRecordWire {
    #[serde(default = "default_session_version")]
    pub version: u32,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub cli: String,
    #[serde(default)]
    pub runtime_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default = "default_session_next_seq")]
    pub next_seq: u64,
    #[serde(default)]
    pub provider_sessions: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub runs: Vec<super::agent::Run>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_state: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub metadata: serde_json::Map<String, Value>,
}

fn session_segment(id: &str) -> Result<&str> {
    let trimmed = id.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed.as_bytes()[0].is_ascii_alphanumeric()
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        Ok(trimmed)
    } else {
        Err(Error::Invalid("session_id"))
    }
}

/// Typed client for `/projects/{project_id}/workbench/personal-agent/*` and
/// `/projects/{project_id}/agent-compute/sessions*`.
#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}

impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }

    /// Graceful fallback when the server predates Personal BYO Agent routes.
    pub fn is_route_missing(error: &Error) -> bool {
        matches!(error.status_code(), Some(404 | 405))
    }

    /// Graceful fallback when the server predates cloud-synced BYO session routes.
    pub fn is_route_unsupported(error: &Error) -> bool {
        matches!(error.status_code(), Some(404 | 405 | 501))
    }

    /// Zero-allocation status of the caller's Personal Agent VM in `project_id`.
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

    /// Lazily provision or wake the caller's Personal Agent VM mounted onto `/workspace/repo`.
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

    /// Discover installed BYO CLIs and auth state strictly inside the caller's VM.
    pub fn discover_agents(&self, project_id: &str) -> Result<Vec<DiscoveredCloudCliAgent>> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        let decoded: DiscoverAgentsResponse = services::decode(value, "personal agent discover")?;
        Ok(decoded.agents)
    }

    /// Inspect models, modes, and auth state of one CLI in the caller's VM.
    pub fn inspect_agent(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
    ) -> Result<DiscoveredCloudCliAgent> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent inspect")
    }

    /// Install or upgrade an allowlisted CLI into `/home/node/.local` on the caller's VM.
    pub fn install_agent(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
    ) -> Result<DiscoveredCloudCliAgent> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/install",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent install")
    }

    /// Start headless PKCE OAuth inside the caller's Personal Agent VM.
    pub fn start_auth(&self, project_id: &str, agent_id: CliAgentId) -> Result<CloudCliAuthStart> {
        self.start_auth_with_method(project_id, agent_id, None)
    }

    /// Start OAuth inside the caller's Personal Agent VM with an explicit
    /// method (`loopback` or RFC 8628 `device_code`).
    pub fn start_auth_with_method(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
        method: Option<CloudCliAuthMethod>,
    ) -> Result<CloudCliAuthStart> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/auth/start",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let body = method.map(|m| json!({ "method": m.as_str() }));
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent auth start")
    }

    /// Poll an in-flight OAuth (e.g. RFC 8628 device-code) login session.
    pub fn poll_auth_status(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
        session_id: &str,
    ) -> Result<CloudCliAuthStatus> {
        if session_id.trim().is_empty() {
            return Err(Error::Invalid("personal agent auth status"));
        }
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/auth/status",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: vec![("session_id".to_owned(), session_id.to_owned())],
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent auth status")
    }

    /// Sign out and wipe credentials for one CLI strictly inside the caller's
    /// Personal Agent VM (never touches the user's local machine).
    pub fn logout_agent(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
    ) -> Result<CloudCliAuthLogout> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/auth/logout",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: Some(json!({})),
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent auth logout")
    }

    /// Relay a captured loopback OAuth callback URL or pasted code to the caller's VM.
    pub fn complete_auth(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
        request: &CloudCliAuthCallbackRequest,
    ) -> Result<CloudCliAuthComplete> {
        if request.session_id.trim().is_empty()
            || (request.callback_url.is_none() && request.code.is_none())
        {
            return Err(Error::Invalid("personal agent auth callback"));
        }
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/auth/callback",
            services::segment(project_id)?,
            agent_id.as_str()
        );
        let body = serde_json::to_value(request)
            .map_err(|_| Error::Invalid("personal agent auth callback"))?;
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: Some(body),
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent auth callback")
    }

    /// Issue a single-use 60-second WebSocket ticket for direct NDJSON stdio
    /// execution via the thin resident `execd` daemon inside the caller's VM.
    pub fn issue_exec_ticket(&self, project_id: &str) -> Result<PersonalAgentExecTicket> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/exec/ticket",
            services::segment(project_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent exec ticket")
    }

    /// Execute one BYO CLI turn strictly inside the caller's own Personal Agent VM.
    pub fn run_turn(
        &self,
        project_id: &str,
        request: &PersonalAgentRunRequest,
    ) -> Result<PersonalAgentRunResult> {
        if request.prompt.trim().is_empty() {
            return Err(Error::Invalid("personal agent prompt"));
        }
        let path = format!(
            "/projects/{}/workbench/personal-agent/runs",
            services::segment(project_id)?
        );
        let body =
            serde_json::to_value(request).map_err(|_| Error::Invalid("personal agent run"))?;
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: Some(body),
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent run")
    }

    /// Stop an active BYO CLI run inside the caller's own Personal Agent VM.
    pub fn stop_run(&self, project_id: &str, run_id: &str) -> Result<PersonalAgentStopResult> {
        let path = format!(
            "/projects/{}/workbench/personal-agent/runs/{}/stop",
            services::segment(project_id)?,
            services::segment(run_id)?
        );
        let value = self.transport.request(ApiRequest {
            method: Method::POST,
            path,
            query: Vec::new(),
            body: Some(json!({})),
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent stop")
    }

    /// Lists lightweight summaries and soft-delete tombstones for the caller's
    /// Personal BYO Agent sessions on `project_id` (zero VM wake).
    pub fn list_sessions(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<PersonalAgentSessionList> {
        let path = format!(
            "/projects/{}/agent-compute/sessions",
            services::segment(project_id)?
        );
        let query = if limit > 0 {
            vec![("limit".to_owned(), limit.min(200).to_string())]
        } else {
            Vec::new()
        };
        let value = self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query,
            body: None,
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent sessions list")
    }

    /// Fetches one full Personal BYO Agent session record (runs + native CLI
    /// `provider_sessions`) for cross-device hydration. Returns `Ok(None)` on 404.
    pub fn get_session(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<Option<PersonalAgentSessionRecordWire>> {
        let path = format!(
            "/projects/{}/agent-compute/sessions/{}",
            services::segment(project_id)?,
            session_segment(session_id)?
        );
        match self.transport.request(ApiRequest {
            method: Method::GET,
            path,
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        }) {
            Ok(value) => services::decode(value, "personal agent session").map(Some),
            Err(err) if err.status_code() == Some(404) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Idempotently upserts one Personal BYO Agent session snapshot to the cloud
    /// control plane so the user's other devices stay in sync.
    pub fn upsert_session(
        &self,
        project_id: &str,
        session_id: &str,
        record: &PersonalAgentSessionRecordWire,
    ) -> Result<PersonalAgentSessionRecordWire> {
        let path = format!(
            "/projects/{}/agent-compute/sessions/{}",
            services::segment(project_id)?,
            session_segment(session_id)?
        );
        let body = serde_json::to_value(record)
            .map_err(|_| Error::Invalid("personal agent session upsert"))?;
        let value = self.transport.request(ApiRequest {
            method: Method::PUT,
            path,
            query: Vec::new(),
            body: Some(body),
            idempotency_key: None,
        })?;
        services::decode(value, "personal agent session upsert")
    }

    /// Soft-deletes one Personal BYO Agent session on the cloud control plane
    /// (writing a tombstone so other devices remove it and never resurrect it).
    pub fn delete_session(&self, project_id: &str, session_id: &str) -> Result<()> {
        let path = format!(
            "/projects/{}/agent-compute/sessions/{}",
            services::segment(project_id)?,
            session_segment(session_id)?
        );
        self.transport
            .request(ApiRequest {
                method: Method::DELETE,
                path,
                query: Vec::new(),
                body: None,
                idempotency_key: None,
            })
            .map(|_| ())
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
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
    fn status_open_discover_inspect_install_and_run_wire_contracts() {
        let transport = MockTransport::new(vec![
            Ok(json!({
                "personal_agent": {
                    "id": "wb-alice",
                    "state": "running",
                    "profile": "personal_agent",
                    "workbench_kind": "personal_agent",
                    "host_workbench_id": "wb-host",
                    "collaboration_mode": "fly_host_export",
                    "internet_access": true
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
                    "internet_access": true
                }
            })),
            Ok(json!({
                "agents": [{
                    "id": "claude",
                    "name": "Claude Code",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "binary_path": "/opt/puppyone/agents/bin/claude",
                    "version": "1.0.32",
                    "auth_state": "logged_in"
                }]
            })),
            Ok(json!({
                "id": "claude",
                "name": "Claude Code",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/opt/puppyone/agents/bin/claude",
                "version": "1.0.32",
                "auth_state": "logged_in",
                "models": [{"id": "claude-opus-4-6", "label": "Claude Opus 4.6", "reasoning": ["low", "medium", "high", "max"]}],
                "modes": ["agent", "plan"]
            })),
            Ok(json!({
                "id": "pi",
                "name": "Pi",
                "tier": 2,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/pi",
                "version": "0.14.0",
                "auth_state": "logged_out",
                "models": [],
                "modes": ["agent"]
            })),
            Ok(json!({
                "run_id": "run-42",
                "agent_id": "claude",
                "status": "succeeded",
                "exit_code": 0,
                "text": "Refactored middleware.",
                "stderr": null,
                "events": [{"type": "result"}],
                "sender_user_id": "user-alice"
            })),
            Ok(json!({
                "run_id": "run-42",
                "stopped": true
            })),
        ]);

        let client = Client::new(transport.clone());

        let status = client.status("proj-1").unwrap().unwrap();
        assert!(status.is_running());
        assert_eq!(status.workbench_kind.as_deref(), Some("personal_agent"));
        assert!(status.internet_access);

        let opened = client.open("proj-1").unwrap();
        assert_eq!(opened.id, "wb-alice");

        let discovered = client.discover_agents("proj-1").unwrap();
        assert_eq!(discovered.len(), 1);
        assert!(discovered[0].is_logged_in());

        let inspected = client.inspect_agent("proj-1", CliAgentId::Claude).unwrap();
        assert_eq!(inspected.models[0].id, "claude-opus-4-6");

        let installed = client.install_agent("proj-1", CliAgentId::Copilot).unwrap();
        assert_eq!(installed.id, "pi");
        assert!(installed.installed);

        let run = client
            .run_turn(
                "proj-1",
                &PersonalAgentRunRequest {
                    agent_id: CliAgentId::Claude,
                    prompt: "Refactor auth".into(),
                    model: Some("claude-opus-4-6".into()),
                    reasoning_effort: Some(ReasoningEffort::High),
                    cwd: Some("backend".into()),
                    session_id: Some("shared-thread-7".into()),
                    run_id: None,
                },
            )
            .unwrap();
        assert_eq!(run.run_id, "run-42");
        assert_eq!(run.sender_user_id.as_deref(), Some("user-alice"));
        assert_eq!(run.text, "Refactored middleware.");

        let stopped = client.stop_run("proj-1", "run-42").unwrap();
        assert!(stopped.stopped);

        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs.len(), 7);
        assert_eq!(reqs[0].method, Method::GET);
        assert_eq!(reqs[0].path, "/projects/proj-1/workbench/personal-agent");
        assert_eq!(reqs[1].method, Method::POST);
        assert_eq!(
            reqs[1].path,
            "/projects/proj-1/workbench/personal-agent/open"
        );
        assert_eq!(
            reqs[2].path,
            "/projects/proj-1/workbench/personal-agent/agents"
        );
        assert_eq!(
            reqs[3].path,
            "/projects/proj-1/workbench/personal-agent/agents/claude"
        );
        assert_eq!(
            reqs[4].path,
            "/projects/proj-1/workbench/personal-agent/agents/copilot/install"
        );
        assert_eq!(
            reqs[5].path,
            "/projects/proj-1/workbench/personal-agent/runs"
        );
        assert_eq!(
            reqs[6].path,
            "/projects/proj-1/workbench/personal-agent/runs/run-42/stop"
        );
    }

    #[test]
    fn rejects_path_traversal_and_empty_prompt() {
        let transport = MockTransport::new(vec![]);
        let client = Client::new(transport);
        assert!(matches!(client.status("../etc"), Err(Error::Invalid(_))));
        assert!(matches!(
            client.stop_run("proj-1", "../bad"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            client.run_turn(
                "proj-1",
                &PersonalAgentRunRequest {
                    agent_id: CliAgentId::Codex,
                    prompt: "   ".into(),
                    model: None,
                    reasoning_effort: None,
                    cwd: None,
                    session_id: None,
                    run_id: None,
                },
            ),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn personal_agent_session_sync_routes_round_trip() {
        let transport = MockTransport::new(vec![
            Ok(json!({
                "code": 0,
                "data": {
                    "sessions": [{
                        "session_id": "byo-session-1",
                        "project_id": "proj-1",
                        "cli": "codex",
                        "runtime_id": "cloud-byo-codex",
                        "title": "Check news",
                        "updated_at_ms": 2000,
                        "provider_session_id": "thread-1",
                        "terminal_state": "completed"
                    }],
                    "deleted_session_ids": ["byo-session-old"]
                }
            })),
            Err(Error::Status(404)),
            Ok(json!({
                "code": 0,
                "data": {
                    "version": 1,
                    "session_id": "byo-session-1",
                    "project_id": "proj-1",
                    "cli": "codex",
                    "runtime_id": "cloud-byo-codex",
                    "title": "Check news",
                    "updated_at_ms": 2000,
                    "next_seq": 2,
                    "provider_sessions": {"codex": "thread-1"},
                    "runs": []
                }
            })),
            Ok(json!({"code": 0, "data": {"deleted": true, "session_id": "byo-session-1"}})),
        ]);
        let client = Client::new(transport.clone());

        let listed = client.list_sessions("proj-1", 50).unwrap();
        assert_eq!(listed.sessions.len(), 1);
        assert_eq!(listed.sessions[0].session_id, "byo-session-1");
        assert_eq!(listed.deleted_session_ids, vec!["byo-session-old"]);

        assert!(
            client
                .get_session("proj-1", "byo-session-missing")
                .unwrap()
                .is_none()
        );

        let wire = PersonalAgentSessionRecordWire {
            session_id: "byo-session-1".into(),
            project_id: "proj-1".into(),
            cli: "codex".into(),
            runtime_id: "cloud-byo-codex".into(),
            title: "Check news".into(),
            updated_at_ms: 2000,
            next_seq: 2,
            ..Default::default()
        };
        let saved = client
            .upsert_session("proj-1", "byo-session-1", &wire)
            .unwrap();
        assert_eq!(saved.session_id, "byo-session-1");

        client.delete_session("proj-1", "byo-session-1").unwrap();

        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs[0].path, "/projects/proj-1/agent-compute/sessions");
        assert_eq!(
            reqs[1].path,
            "/projects/proj-1/agent-compute/sessions/byo-session-missing"
        );
        assert_eq!(reqs[2].method, Method::PUT);
        assert_eq!(
            reqs[2].path,
            "/projects/proj-1/agent-compute/sessions/byo-session-1"
        );
        assert_eq!(reqs[3].method, Method::DELETE);
        assert_eq!(
            reqs[3].path,
            "/projects/proj-1/agent-compute/sessions/byo-session-1"
        );
    }
}
