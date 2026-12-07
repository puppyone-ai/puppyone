//! Personal BYO Agent VM client & local OAuth loopback callback relay
//! (`docs/architecture/19-cloud-workspace-and-agent-topology.md`).
//!
//! Each Space member owns an isolated Tier-2 `personal_agent` Fly VM mounted
//! onto the Project Host VM's `/workspace/repo` over private 6pn NFS. Personal
//! OAuth credentials (`~/.claude`, `~/.codex`, `~/.local/share/opencode`, etc.)
//! live exclusively on that member's persistent `/home/node` volume and never
//! touch PuppyOne's database or another member's VM.
//!
//! Because OAuth providers redirect to `http://localhost:<port>/callback`, the
//! desktop client binds a short-lived loopback relay strictly on `127.0.0.1`
//! for the exact `callback_port` emitted by `POST .../auth/start`, captures the
//! redirect URL, and posts it back to `POST .../auth/callback` so the remote
//! CLI completes PKCE token exchange locally inside the user's own VM.

use super::services::{self, Error, Result, Transport};
use crate::cloud::auth::{Cancellation, model::ApiRequest};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Allowlisted BYO CLI agents managed inside a member's Personal Agent VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CliAgentId {
    Claude,
    Codex,
    Opencode,
    Pi,
}

impl CliAgentId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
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

/// Typed client for `/projects/{project_id}/workbench/personal-agent/*`.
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
    pub fn start_auth(
        &self,
        project_id: &str,
        agent_id: CliAgentId,
    ) -> Result<CloudCliAuthStart> {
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
}

/// Failures from the local loopback OAuth callback relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopbackRelayError {
    BindFailed(String),
    TimedOut,
    Cancelled,
    MalformedRequest,
    Io(String),
}

const OAUTH_SUCCESS_HTML: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\">",
    "<title>PuppyOne Sign-In</title>",
    "<style>body{font-family:-apple-system,BlinkMacSystemFont,sans-serif;",
    "display:flex;align-items:center;justify-content:center;min-height:100vh;",
    "margin:0;background:#0e1014;color:#f3f4f6;}",
    ".card{padding:28px 32px;border-radius:14px;background:#171a21;",
    "border:1px solid #262b36;text-align:center;max-width:420px;}",
    "h1{font-size:18px;margin:0 0 8px;}p{font-size:14px;color:#9ca3af;margin:0;}</style>",
    "</head><body><div class=\"card\">",
    "<h1>Signed in</h1>",
    "<p>Credentials were verified and saved inside your Personal Agent VM. You may close this tab and return to PuppyOne.</p>",
    "</div></body></html>"
);

const OAUTH_FAILURE_HTML: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\">",
    "<title>PuppyOne Sign-In Failed</title>",
    "<style>body{font-family:-apple-system,BlinkMacSystemFont,sans-serif;",
    "display:flex;align-items:center;justify-content:center;min-height:100vh;",
    "margin:0;background:#0e1014;color:#f3f4f6;}",
    ".card{padding:28px 32px;border-radius:14px;background:#171a21;",
    "border:1px solid #4c1d24;text-align:center;max-width:420px;}",
    "h1{font-size:18px;margin:0 0 8px;color:#f87171;}p{font-size:14px;color:#9ca3af;margin:0;}</style>",
    "</head><body><div class=\"card\">",
    "<h1>Sign-in did not complete</h1>",
    "<p>Your Personal Agent VM could not finish the authorization callback. Return to PuppyOne to see the error and retry.</p>",
    "</div></body></html>"
);

/// Short-lived local HTTP listener bound strictly to loopback (`127.0.0.1:<port>`,
/// plus best-effort `[::1]:<port>`) that captures the browser's OAuth redirect
/// (`GET /auth/callback?code=...&state=...`) so the desktop client can relay it
/// into the user's remote Personal Agent VM.
pub struct LoopbackOAuthRelay {
    listeners: Vec<TcpListener>,
    port: u16,
}

impl LoopbackOAuthRelay {
    /// Bind strictly on loopback (`127.0.0.1:<port>`, plus best-effort IPv6
    /// `[::1]:<port>` when available; never wildcard `0.0.0.0` or `[::]`).
    /// Pass `port = 0` to let the OS assign an ephemeral loopback port (tests).
    pub fn bind(port: u16) -> std::result::Result<Self, LoopbackRelayError> {
        let ipv4_addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut last_err = None;
        let mut ipv4_opt = None;
        let attempts = if port == 0 { 1 } else { 10 };
        for attempt in 0..attempts {
            match TcpListener::bind(ipv4_addr) {
                Ok(l) => {
                    ipv4_opt = Some(l);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && attempt + 1 < attempts => {
                    last_err = Some(e);
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        let ipv4 = ipv4_opt.ok_or_else(|| {
            LoopbackRelayError::BindFailed(
                last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "address in use".to_owned()),
            )
        })?;
        let actual_port = ipv4
            .local_addr()
            .map_err(|e| LoopbackRelayError::BindFailed(e.to_string()))?
            .port();
        ipv4.set_nonblocking(true)
            .map_err(|e| LoopbackRelayError::Io(e.to_string()))?;

        let mut listeners = vec![ipv4];
        let ipv6_addr = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], actual_port));
        if let Ok(ipv6) = TcpListener::bind(ipv6_addr)
            && ipv6.set_nonblocking(true).is_ok()
        {
            listeners.push(ipv6);
        }

        Ok(Self {
            listeners,
            port: actual_port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Block until a valid OAuth callback arrives, `timeout` expires, or
    /// `cancel` is triggered. Returns the normalized `http://localhost:<port><target>`
    /// URL suitable for `Client::complete_auth`.
    pub fn wait_for_callback(
        self,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> std::result::Result<String, LoopbackRelayError> {
        self.wait_for_callback_on_path(None, timeout, cancel)
    }

    /// Like [`wait_for_callback`](Self::wait_for_callback), optionally filtering
    /// to an exact `expected_path` (e.g. `"/auth/callback"`). Non-matching paths
    /// receive `404` / `204` without aborting the listener.
    pub fn wait_for_callback_on_path(
        self,
        expected_path: Option<&str>,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> std::result::Result<String, LoopbackRelayError> {
        let (callback_url, mut stream) = self.accept_callback(expected_path, timeout, cancel)?;
        let _ = write_http_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            OAUTH_SUCCESS_HTML,
        );
        Ok(callback_url)
    }

    fn accept_callback(
        self,
        expected_path: Option<&str>,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> std::result::Result<(String, TcpStream), LoopbackRelayError> {
        let deadline = Instant::now() + timeout;
        let stopped = Arc::new(AtomicBool::new(false));
        let expected_path: Option<Arc<str>> = expected_path.map(Arc::from);
        let (tx, rx) = mpsc::sync_channel::<(String, TcpStream)>(4);
        let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
        let port = self.port;
        let listeners = self.listeners;

        let result = loop {
            if cancel.is_cancelled() {
                break Err(LoopbackRelayError::Cancelled);
            }
            if Instant::now() >= deadline {
                break Err(LoopbackRelayError::TimedOut);
            }
            if let Ok(captured) = rx.try_recv() {
                break Ok(captured);
            }

            workers.retain(|w| !w.is_finished());

            let mut accepted_any = false;
            let mut fatal_io: Option<io::Error> = None;
            for listener in &listeners {
                loop {
                    match listener.accept() {
                        Ok((mut stream, peer)) => {
                            accepted_any = true;
                            if !peer.ip().is_loopback()
                                || workers.len() >= MAX_CONCURRENT_LOOPBACK_WORKERS
                            {
                                let _ = write_http_response(
                                    &mut stream,
                                    "503 Service Unavailable",
                                    "text/plain; charset=utf-8",
                                    "Service unavailable",
                                );
                                continue;
                            }
                            let stopped_bg = stopped.clone();
                            let cancel_bg = cancel.clone();
                            let expected_bg = expected_path.clone();
                            let tx_bg = tx.clone();
                            workers.push(thread::spawn(move || {
                                if let Some(callback_url) = handle_loopback_connection(
                                    &mut stream,
                                    port,
                                    expected_bg.as_deref(),
                                    &stopped_bg,
                                    &cancel_bg,
                                ) && let Err(
                                    mpsc::TrySendError::Full((_, mut dup))
                                    | mpsc::TrySendError::Disconnected((_, mut dup)),
                                ) = tx_bg.try_send((callback_url, stream))
                                {
                                    let _ = write_http_response(
                                        &mut dup,
                                        "409 Conflict",
                                        "text/plain; charset=utf-8",
                                        "Sign-in already completed",
                                    );
                                }
                            }));
                        }
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                        Err(err) => {
                            fatal_io = Some(err);
                            break;
                        }
                    }
                }
                if fatal_io.is_some() {
                    break;
                }
            }
            if let Some(err) = fatal_io {
                break Err(LoopbackRelayError::Io(err.to_string()));
            }
            if !accepted_any {
                thread::sleep(Duration::from_millis(20));
            }
        };

        // Release bound loopback ports immediately before joining worker threads.
        stopped.store(true, Ordering::SeqCst);
        drop(listeners);
        for worker in workers {
            let _ = worker.join();
        }
        while let Ok((_, mut extra)) = rx.try_recv() {
            let _ = write_http_response(
                &mut extra,
                "409 Conflict",
                "text/plain; charset=utf-8",
                "Sign-in already completed",
            );
        }
        result
    }
}

const MAX_CONCURRENT_LOOPBACK_WORKERS: usize = 8;
const MAX_LOOPBACK_HEAD_BYTES: usize = 64 * 1024;
const MAX_LOOPBACK_BODY_BYTES: usize = 16 * 1024;
const MAX_LEADING_EMPTY_LINES: usize = 8;
const LOOPBACK_READ_DEADLINE: Duration = Duration::from_secs(5);

struct ParsedLoopbackHttp {
    method: String,
    raw_target: String,
    content_type: Option<String>,
    body: Vec<u8>,
}

enum ReadHttpOutcome {
    Complete(ParsedLoopbackHttp),
    /// Peer closed without sending bytes, timed out (e.g. Chrome speculative
    /// preconnect), or the relay stopped while reading.
    Ignored,
    /// Client exceeded header/body size limits -> respond 413.
    PayloadTooLarge,
    /// Client sent syntactically invalid HTTP -> respond 400.
    BadRequest(&'static str),
}

fn find_header_terminator(slice: &[u8]) -> Option<(usize, usize)> {
    // Returns `(headers_end_exclusive, body_start)` relative to `slice`.
    let mut i = 0;
    while i < slice.len() {
        if i + 3 < slice.len()
            && slice[i] == b'\r'
            && slice[i + 1] == b'\n'
            && slice[i + 2] == b'\r'
            && slice[i + 3] == b'\n'
        {
            return Some((i, i + 4));
        }
        if i + 1 < slice.len() && slice[i] == b'\n' && slice[i + 1] == b'\n' {
            return Some((i, i + 2));
        }
        i += 1;
    }
    None
}

fn skip_leading_empty_lines(buf: &[u8]) -> std::result::Result<Option<usize>, ()> {
    let mut idx = 0;
    let mut empty_lines = 0usize;
    while idx < buf.len() {
        if buf[idx] == b'\r' {
            if idx + 1 >= buf.len() {
                // Lone trailing CR at end of chunk — wait for following LF.
                return Ok(None);
            }
            if buf[idx + 1] != b'\n' {
                return Err(());
            }
            idx += 2;
            empty_lines += 1;
        } else if buf[idx] == b'\n' {
            idx += 1;
            empty_lines += 1;
        } else {
            return Ok(Some(idx));
        }
        if empty_lines > MAX_LEADING_EMPTY_LINES {
            return Err(());
        }
    }
    Ok(None)
}

fn read_http_request(
    stream: &mut TcpStream,
    stopped: &AtomicBool,
    cancel: &Cancellation,
) -> ReadHttpOutcome {
    if stream.set_nonblocking(true).is_err() {
        return ReadHttpOutcome::Ignored;
    }
    let deadline = Instant::now() + LOOPBACK_READ_DEADLINE;
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];

    // Phase 1: read full HTTP request head until `\r\n\r\n` (or `\n\n`),
    // ignoring RFC 9112 §2.2 leading empty lines.
    let (head_start, head_end, body_start) = loop {
        if stopped.load(Ordering::SeqCst) || cancel.is_cancelled() || Instant::now() >= deadline {
            return ReadHttpOutcome::Ignored;
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return ReadHttpOutcome::Ignored;
                }
                return ReadHttpOutcome::BadRequest("truncated_eof");
            }
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                let start = match skip_leading_empty_lines(&buf) {
                    Ok(Some(idx)) => idx,
                    Ok(None) => {
                        if buf.len() > MAX_LOOPBACK_HEAD_BYTES {
                            return ReadHttpOutcome::PayloadTooLarge;
                        }
                        continue;
                    }
                    Err(()) => return ReadHttpOutcome::BadRequest("invalid_leading_lines"),
                };
                if let Some((rel_end, rel_body)) = find_header_terminator(&buf[start..]) {
                    break (start, start + rel_end, start + rel_body);
                }
                if buf.len().saturating_sub(start) > MAX_LOOPBACK_HEAD_BYTES {
                    return ReadHttpOutcome::PayloadTooLarge;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return ReadHttpOutcome::Ignored,
        }
    };

    let (method, raw_target, content_length, content_type) = {
        let head_text = String::from_utf8_lossy(&buf[head_start..head_end]);
        let mut lines = head_text.split('\n').map(|l| l.trim_end_matches('\r'));
        let Some(request_line) = lines.next() else {
            return ReadHttpOutcome::BadRequest("missing_request_line");
        };
        let mut parts = request_line.split_whitespace();
        let Some(method) = parts.next() else {
            return ReadHttpOutcome::BadRequest("missing_method");
        };
        let Some(raw_target) = parts.next() else {
            return ReadHttpOutcome::BadRequest("missing_target");
        };
        let Some(version) = parts.next() else {
            return ReadHttpOutcome::BadRequest("missing_version");
        };
        if !version.starts_with("HTTP/") || parts.next().is_some() {
            return ReadHttpOutcome::BadRequest("invalid_request_line");
        }

        let mut content_length: usize = 0;
        let mut content_type: Option<String> = None;
        for header in lines {
            if header.is_empty() {
                continue;
            }
            let Some((name, value)) = header.split_once(':') else {
                continue;
            };
            let name = name.trim();
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                let Ok(parsed_len) = value.parse::<usize>() else {
                    return ReadHttpOutcome::BadRequest("invalid_content_length");
                };
                if parsed_len > MAX_LOOPBACK_BODY_BYTES {
                    return ReadHttpOutcome::PayloadTooLarge;
                }
                content_length = parsed_len;
            } else if name.eq_ignore_ascii_case("content-type") {
                content_type = Some(value.to_owned());
            }
        }
        (
            method.to_ascii_uppercase(),
            raw_target.to_owned(),
            content_length,
            content_type,
        )
    };

    // Phase 2: drain bounded body bytes so closing the socket never sends TCP RST.
    let target_total = body_start.saturating_add(content_length);
    while buf.len() < target_total {
        if stopped.load(Ordering::SeqCst) || cancel.is_cancelled() || Instant::now() >= deadline {
            return ReadHttpOutcome::Ignored;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return ReadHttpOutcome::BadRequest("truncated_body"),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return ReadHttpOutcome::Ignored,
        }
    }

    let body = if content_length > 0 {
        buf[body_start..target_total].to_vec()
    } else {
        Vec::new()
    };

    ReadHttpOutcome::Complete(ParsedLoopbackHttp {
        method,
        raw_target,
        content_type,
        body,
    })
}

/// Extracts the expected loopback callback path (e.g. `"/auth/callback"`) from
/// an OAuth authorization URL's `redirect_uri` query parameter.
fn expected_callback_path(auth_url: &str, expected_port: u16) -> Option<String> {
    let parsed = url::Url::parse(auth_url).ok()?;
    let (_, redirect_raw) = parsed.query_pairs().find(|(k, _)| k == "redirect_uri")?;
    let redirect = url::Url::parse(&redirect_raw).ok()?;
    if redirect.scheme() != "http" {
        return None;
    }
    if !matches!(
        redirect.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    ) {
        return None;
    }
    if redirect.port().unwrap_or(80) != expected_port {
        return None;
    }
    let path = redirect.path();
    Some(if path.is_empty() {
        "/".to_owned()
    } else {
        path.to_owned()
    })
}

/// Normalizes an HTTP request-target into origin-form (`/<path>[?<query>]`),
/// accepting both origin-form and RFC 9112 §3.2.2 absolute-form loopback URIs
/// (such as `http://127.0.0.1:<port>/auth/callback?...` forwarded by local
/// proxies or browser proxy extensions) while rejecting non-loopback targets.
fn normalize_loopback_target(raw_target: &str, expected_port: u16) -> Option<String> {
    let target = raw_target.trim();
    if target.is_empty() || target.bytes().any(|b| b < 0x21 || b == 0x7f) {
        return None;
    }
    if target.starts_with('/') {
        let without_fragment = target.split('#').next().unwrap_or(target);
        return Some(without_fragment.to_owned());
    }
    let parsed = url::Url::parse(target).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    if !matches!(
        parsed.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    ) {
        return None;
    }
    if parsed.port().unwrap_or(80) != expected_port {
        return None;
    }
    let path = if parsed.path().is_empty() {
        "/"
    } else {
        parsed.path()
    };
    Some(match parsed.query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_owned(),
    })
}

fn is_static_browser_probe(path: &str) -> bool {
    matches!(
        path,
        "/favicon.ico"
            | "/robots.txt"
            | "/apple-touch-icon.png"
            | "/apple-touch-icon-precomposed.png"
    ) || path.starts_with("/apple-touch-icon-")
}

/// Secret-free diagnostic summary of a request path (strips query parameters).
fn sanitize_target_for_log(raw_target: &str) -> String {
    let no_query = raw_target
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(96)
        .collect::<String>();
    if no_query.is_empty() {
        "<empty>".to_owned()
    } else {
        no_query
    }
}

fn handle_loopback_connection(
    stream: &mut TcpStream,
    port: u16,
    expected_path: Option<&str>,
    stopped: &AtomicBool,
    cancel: &Cancellation,
) -> Option<String> {
    let req = match read_http_request(stream, stopped, cancel) {
        ReadHttpOutcome::Complete(req) => req,
        ReadHttpOutcome::Ignored => return None,
        ReadHttpOutcome::PayloadTooLarge => {
            po_platform::diagnosticln!(
                "personal-agent loopback OAuth relay rejected oversized request on port {port}"
            );
            let _ = write_http_response(
                stream,
                "413 Payload Too Large",
                "text/plain; charset=utf-8",
                "Request too large",
            );
            return None;
        }
        ReadHttpOutcome::BadRequest(reason) => {
            po_platform::diagnosticln!(
                "personal-agent loopback OAuth relay ignored malformed request ({reason}) on port {port}"
            );
            let _ = write_http_response(
                stream,
                "400 Bad Request",
                "text/plain; charset=utf-8",
                "Invalid OAuth callback request",
            );
            return None;
        }
    };

    if req.method == "OPTIONS" {
        let _ = write_raw_http(
            stream,
            b"HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Private-Network: true\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        );
        return None;
    }

    if req.method == "HEAD" {
        let _ = write_raw_http(
            stream,
            b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        );
        return None;
    }

    if req.method != "GET" && req.method != "POST" {
        po_platform::diagnosticln!(
            "personal-agent loopback OAuth relay ignored {} {} on port {port}",
            req.method,
            sanitize_target_for_log(&req.raw_target)
        );
        let _ = write_raw_http(
            stream,
            b"HTTP/1.1 405 Method Not Allowed\r\nAllow: GET, POST, OPTIONS\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 18\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nMethod not allowed",
        );
        return None;
    }

    let Some(mut origin_target) = normalize_loopback_target(&req.raw_target, port) else {
        po_platform::diagnosticln!(
            "personal-agent loopback OAuth relay rejected target {} {} on port {port}",
            req.method,
            sanitize_target_for_log(&req.raw_target)
        );
        let _ = write_http_response(
            stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            "Invalid OAuth callback target",
        );
        return None;
    };

    let path = origin_target
        .split('?')
        .next()
        .unwrap_or("")
        .to_owned();

    if is_static_browser_probe(&path) {
        let _ = write_raw_http(
            stream,
            b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        );
        return None;
    }

    if let Some(expected) = expected_path
        && path != expected
    {
        po_platform::diagnosticln!(
            "personal-agent loopback OAuth relay ignored non-callback path {} (expected {}) on port {port}",
            sanitize_target_for_log(&path),
            expected
        );
        let _ = write_http_response(
            stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            "Not found",
        );
        return None;
    }

    if req.method == "POST" && !origin_target.contains('?') {
        let is_form = req
            .content_type
            .as_deref()
            .and_then(|ct| ct.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/x-www-form-urlencoded"));
        let body_str = std::str::from_utf8(&req.body).ok().map(str::trim);
        if is_form
            && let Some(form) = body_str
            && !form.is_empty()
            && !form.bytes().any(|b| b < 0x21 || b == 0x7f)
            && (form.contains("code=") || form.contains("error="))
        {
            origin_target = format!("{path}?{form}");
        } else {
            po_platform::diagnosticln!(
                "personal-agent loopback OAuth relay ignored POST {} without callback parameters on port {port}",
                sanitize_target_for_log(&path)
            );
            let _ = write_http_response(
                stream,
                "400 Bad Request",
                "text/plain; charset=utf-8",
                "Missing OAuth callback parameters",
            );
            return None;
        }
    }

    Some(format!("http://localhost:{port}{origin_target}"))
}

fn write_raw_http(stream: &mut TcpStream, bytes: &[u8]) -> io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream.write_all(bytes)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    write_raw_http(stream, response.as_bytes())
}

/// Errors returned by the end-to-end loopback OAuth flow helper.
#[derive(Clone, Debug, PartialEq)]
pub enum OAuthFlowError {
    MissingAuthUrl,
    UnsupportedMode(String),
    Relay(LoopbackRelayError),
    BrowserOpen(String),
    DeviceFailed(String),
    Api(Error),
}

/// Polls an RFC 8628 device-code OAuth session inside the caller's Personal
/// Agent VM until authorization succeeds, fails, expires, times out, or is
/// cancelled. Zero tokens or callback codes pass through PuppyOne's backend.
pub fn poll_device_code_auth(
    client: &Client,
    project_id: &str,
    agent_id: CliAgentId,
    session_id: &str,
    timeout: Duration,
    poll_interval: Duration,
    cancel: &Cancellation,
) -> std::result::Result<CloudCliAuthStatus, OAuthFlowError> {
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.is_cancelled() {
            return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
        }
        if Instant::now() >= deadline {
            return Err(OAuthFlowError::Relay(LoopbackRelayError::TimedOut));
        }
        let status = client
            .poll_auth_status(project_id, agent_id, session_id)
            .map_err(OAuthFlowError::Api)?;
        if status.is_logged_in() {
            return Ok(status);
        }
        if !status.is_pending() {
            let msg = status
                .error
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if status.status == "expired" {
                        "Device code expired. Start sign-in again.".to_owned()
                    } else {
                        "Device authorization did not complete.".to_owned()
                    }
                });
            return Err(OAuthFlowError::DeviceFailed(msg));
        }
        let step_deadline = (Instant::now() + poll_interval).min(deadline);
        while Instant::now() < step_deadline {
            if cancel.is_cancelled() {
                return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
            }
            thread::sleep(Duration::from_millis(120));
        }
    }
}

/// Full local-browser PKCE OAuth handoff for a remote Personal BYO Agent VM:
/// 1. Binds loopback (`127.0.0.1:<callback_port>` + best-effort `[::1]`) before
///    opening the browser (zero race).
/// 2. Opens `start.auth_url` in the user's system browser via `open_browser`.
/// 3. Captures the loopback redirect and relays it via `client.complete_auth`.
pub fn complete_oauth_via_loopback<F>(
    client: &Client,
    project_id: &str,
    agent_id: CliAgentId,
    start: &CloudCliAuthStart,
    timeout: Duration,
    cancel: &Cancellation,
    open_browser: F,
) -> std::result::Result<CloudCliAuthComplete, OAuthFlowError>
where
    F: FnOnce(&str) -> std::result::Result<(), String>,
{
    let auth_url = start
        .auth_url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .ok_or(OAuthFlowError::MissingAuthUrl)?;
    let port = start
        .callback_port
        .ok_or_else(|| OAuthFlowError::UnsupportedMode(start.mode.clone()))?;
    let expected_path = expected_callback_path(auth_url, port);

    let relay = LoopbackOAuthRelay::bind(port).map_err(OAuthFlowError::Relay)?;
    open_browser(auth_url).map_err(OAuthFlowError::BrowserOpen)?;
    let (callback_url, mut stream) = relay
        .accept_callback(expected_path.as_deref(), timeout, cancel)
        .map_err(OAuthFlowError::Relay)?;

    let outcome = client
        .complete_auth(
            project_id,
            agent_id,
            &CloudCliAuthCallbackRequest {
                session_id: start.session_id.clone(),
                callback_url: Some(callback_url),
                code: None,
            },
        )
        .map_err(OAuthFlowError::Api);

    match &outcome {
        Ok(completed) if completed.is_logged_in() => {
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                OAUTH_SUCCESS_HTML,
            );
        }
        _ => {
            let _ = write_http_response(
                &mut stream,
                "502 Bad Gateway",
                "text/html; charset=utf-8",
                OAUTH_FAILURE_HTML,
            );
        }
    }

    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex, thread};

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

        let installed = client.install_agent("proj-1", CliAgentId::Pi).unwrap();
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
        assert_eq!(reqs[1].path, "/projects/proj-1/workbench/personal-agent/open");
        assert_eq!(reqs[2].path, "/projects/proj-1/workbench/personal-agent/agents");
        assert_eq!(reqs[3].path, "/projects/proj-1/workbench/personal-agent/agents/claude");
        assert_eq!(reqs[4].path, "/projects/proj-1/workbench/personal-agent/agents/pi/install");
        assert_eq!(reqs[5].path, "/projects/proj-1/workbench/personal-agent/runs");
        assert_eq!(reqs[6].path, "/projects/proj-1/workbench/personal-agent/runs/run-42/stop");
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
    fn loopback_relay_ignores_favicon_and_relays_oauth_callback_end_to_end() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();

        let client_handle = thread::spawn(move || {
            // 1. Browser probes /favicon.ico first -> relay returns 204 and keeps waiting.
            let mut fav = TcpStream::connect(("127.0.0.1", port)).unwrap();
            fav.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            let mut fav_resp = String::new();
            fav.read_to_string(&mut fav_resp).unwrap();
            assert!(fav_resp.starts_with("HTTP/1.1 204"));

            // 2. OAuth provider redirects browser to /callback?code=...&state=...
            let mut cb = TcpStream::connect(("127.0.0.1", port)).unwrap();
            cb.write_all(
                b"GET /callback?code=pkce_code_99&state=st_abc HTTP/1.1\r\nHost: localhost\r\n\r\n",
            )
            .unwrap();
            let mut cb_resp = String::new();
            cb.read_to_string(&mut cb_resp).unwrap();
            assert!(cb_resp.starts_with("HTTP/1.1 200 OK"));
            assert!(cb_resp.contains("Signed in"));
        });

        let captured = relay
            .wait_for_callback(Duration::from_secs(5), &cancel)
            .unwrap();
        client_handle.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/callback?code=pkce_code_99&state=st_abc")
        );

        // Verify end-to-end complete_oauth_via_loopback posts captured URL to backend.
        let transport = MockTransport::new(vec![Ok(json!({
            "status": "logged_in",
            "agent_id": "claude",
            "auth_state": "logged_in",
            "exit_code": 0
        }))]);
        let client = Client::new(transport.clone());

        // Pick a free ephemeral port by binding & releasing just for the test setup.
        let free_port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let start = CloudCliAuthStart {
            session_id: "sess-1".into(),
            agent_id: "claude".into(),
            auth_url: Some(format!(
                "https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{free_port}%2Fcallback"
            )),
            callback_port: Some(free_port),
            user_code: None,
            mode: "loopback_relay".into(),
            expires_at: None,
        };

        let done = complete_oauth_via_loopback(
            &client,
            "proj-1",
            CliAgentId::Claude,
            &start,
            Duration::from_secs(5),
            &Cancellation::default(),
            move |url| {
                assert!(url.starts_with("https://claude.ai/oauth/authorize"));
                thread::spawn(move || {
                    let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    stream
                        .write_all(b"GET /callback?code=ok123&state=xyz HTTP/1.1\r\nHost: localhost\r\n\r\n")
                        .unwrap();
                    let mut sink = String::new();
                    let _ = stream.read_to_string(&mut sink);
                });
                Ok(())
            },
        )
        .unwrap();

        assert!(done.is_logged_in());
        let reqs = transport.recorded.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(
            reqs[0].path,
            "/projects/proj-1/workbench/personal-agent/agents/claude/auth/callback"
        );
        assert_eq!(
            reqs[0].body,
            Some(json!({
                "session_id": "sess-1",
                "callback_url": format!("http://localhost:{free_port}/callback?code=ok123&state=xyz")
            }))
        );
    }

    #[test]
    fn loopback_relay_respects_cancellation() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let cancel = Cancellation::default();
        cancel.cancel();
        let err = relay
            .wait_for_callback(Duration::from_secs(5), &cancel)
            .unwrap_err();
        assert_eq!(err, LoopbackRelayError::Cancelled);
    }

    #[test]
    fn loopback_relay_reassembles_fragmented_tcp_request_line() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();

        let sender = thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_nodelay(true).unwrap();
            stream.write_all(b"GET /callback?code=part1").unwrap();
            stream.flush().unwrap();
            thread::sleep(Duration::from_millis(25));
            stream
                .write_all(b"_part2&state=st_split HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"));
        });

        let captured = relay
            .wait_for_callback(Duration::from_secs(5), &cancel)
            .unwrap();
        sender.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/callback?code=part1_part2&state=st_split")
        );
    }

    #[test]
    fn loopback_oauth_returns_502_failure_page_when_vm_callback_fails() {
        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free_port = probe.local_addr().unwrap().port();
        drop(probe);

        let transport = MockTransport::new(vec![Err(Error::Status(502))]);
        let client = Client::new(transport);
        let start = CloudCliAuthStart {
            session_id: "sess-fail".into(),
            agent_id: "codex".into(),
            auth_url: Some(format!(
                "https://auth.openai.com/oauth/authorize?redirect_uri=http://localhost:{free_port}/auth/callback"
            )),
            callback_port: Some(free_port),
            user_code: None,
            mode: "loopback".into(),
            expires_at: None,
        };
        let cancel = Cancellation::default();
        let browser_response = Arc::new(Mutex::new(String::new()));
        let browser_response_clone = browser_response.clone();
        let handle_slot = Arc::new(Mutex::new(None));
        let handle_slot_clone = handle_slot.clone();

        let err = complete_oauth_via_loopback(
            &client,
            "proj-1",
            CliAgentId::Codex,
            &start,
            Duration::from_secs(5),
            &cancel,
            move |_url| {
                let handle = thread::spawn(move || {
                    let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    stream
                        .write_all(b"GET /auth/callback?code=bad&state=xyz HTTP/1.1\r\nHost: localhost\r\n\r\n")
                        .unwrap();
                    stream.flush().unwrap();
                    let mut resp = String::new();
                    let _ = stream.read_to_string(&mut resp);
                    *browser_response_clone.lock().unwrap() = resp;
                });
                *handle_slot_clone.lock().unwrap() = Some(handle);
                Ok(())
            },
        )
        .unwrap_err();

        assert!(matches!(err, OAuthFlowError::Api(Error::Status(502))));
        if let Some(handle) = handle_slot.lock().unwrap().take() {
            handle.join().unwrap();
        }
        let resp = browser_response.lock().unwrap();
        assert!(resp.starts_with("HTTP/1.1 502 Bad Gateway"), "got: {resp}");
        assert!(resp.contains("Sign-in did not complete"));
    }

    #[test]
    fn loopback_relay_accepts_absolute_form_proxy_uris_for_loopback_only() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();

        let client_handle = thread::spawn(move || {
            // 1. Non-loopback absolute URI must be rejected with 400 and NOT abort the relay.
            let mut evil = TcpStream::connect(("127.0.0.1", port)).unwrap();
            evil.write_all(
                b"GET http://evil.example/auth/callback?code=steal HTTP/1.1\r\nHost: evil.example\r\n\r\n",
            )
            .unwrap();
            let mut evil_resp = String::new();
            evil.read_to_string(&mut evil_resp).unwrap();
            assert!(
                evil_resp.starts_with("HTTP/1.1 400 Bad Request"),
                "expected 400 for non-loopback proxy URI, got: {evil_resp}"
            );

            // 2. Wrong-port loopback URI must also be rejected with 400 and NOT abort.
            let wrong_port = if port == 65535 { port - 1 } else { port + 1 };
            let mut wrong = TcpStream::connect(("127.0.0.1", port)).unwrap();
            wrong
                .write_all(
                    format!(
                        "GET http://127.0.0.1:{wrong_port}/auth/callback?code=wrong HTTP/1.1\r\nHost: 127.0.0.1:{wrong_port}\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
            let mut wrong_resp = String::new();
            wrong.read_to_string(&mut wrong_resp).unwrap();
            assert!(wrong_resp.starts_with("HTTP/1.1 400 Bad Request"));

            // 3. Valid RFC 9112 §3.2.2 absolute-form 127.0.0.1 URI (as forwarded by a local proxy).
            let mut cb = TcpStream::connect(("127.0.0.1", port)).unwrap();
            cb.write_all(
                format!(
                    "GET http://127.0.0.1:{port}/auth/callback?code=ac.1.proxy_code&state=st_proxy HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nProxy-Connection: keep-alive\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            let mut cb_resp = String::new();
            cb.read_to_string(&mut cb_resp).unwrap();
            assert!(cb_resp.starts_with("HTTP/1.1 200 OK"), "got: {cb_resp}");
            assert!(cb_resp.contains("Signed in"));
        });

        let captured = relay
            .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
            .unwrap();
        client_handle.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/auth/callback?code=ac.1.proxy_code&state=st_proxy")
        );
    }

    #[test]
    fn loopback_relay_accepts_absolute_form_localhost_and_leading_crlf() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();

        let client_handle = thread::spawn(move || {
            let mut cb = TcpStream::connect(("127.0.0.1", port)).unwrap();
            cb.write_all(
                format!(
                    "\r\n\r\nGET http://localhost:{port}/auth/callback?code=lead_ok&state=st_lead#frag HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            let mut resp = String::new();
            cb.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
        });

        let captured = relay
            .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
            .unwrap();
        client_handle.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/auth/callback?code=lead_ok&state=st_lead")
        );
    }

    #[test]
    fn loopback_relay_survives_preconnects_preflights_probes_and_garbage_without_aborting() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();

        let client_handle = thread::spawn(move || {
            // 1. Chrome speculative TCP preconnect: opens socket and sends 0 bytes while real callback arrives!
            let _idle_preconnect = TcpStream::connect(("127.0.0.1", port)).unwrap();

            // 2. Immediate EOF connection.
            let eof_sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
            drop(eof_sock);

            // 3. Chrome Private Network Access OPTIONS preflight.
            let mut opt = TcpStream::connect(("127.0.0.1", port)).unwrap();
            opt.write_all(
                b"OPTIONS /auth/callback HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://auth.openai.com\r\nAccess-Control-Request-Private-Network: true\r\n\r\n",
            )
            .unwrap();
            let mut opt_resp = String::new();
            opt.read_to_string(&mut opt_resp).unwrap();
            assert!(opt_resp.starts_with("HTTP/1.1 204 No Content"), "got: {opt_resp}");
            assert!(opt_resp.contains("Access-Control-Allow-Private-Network: true"));

            // 4. HEAD probe + static browser probes + wrong path + disallowed method + malformed garbage.
            for (raw, expected_status) in [
                (
                    "HEAD /auth/callback HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    "HTTP/1.1 204 No Content",
                ),
                (
                    "GET /robots.txt HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    "HTTP/1.1 204 No Content",
                ),
                (
                    "GET /apple-touch-icon.png HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    "HTTP/1.1 204 No Content",
                ),
                (
                    "GET /unrelated?foo=bar HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    "HTTP/1.1 404 Not Found",
                ),
                (
                    "PUT /auth/callback HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    "HTTP/1.1 405 Method Not Allowed",
                ),
                (
                    "NOT_EVEN_HTTP\r\n\r\n",
                    "HTTP/1.1 400 Bad Request",
                ),
            ] {
                let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                s.write_all(raw.as_bytes()).unwrap();
                let mut resp = String::new();
                s.read_to_string(&mut resp).unwrap();
                assert!(
                    resp.starts_with(expected_status),
                    "for {raw:?} expected {expected_status}, got: {resp}"
                );
            }

            // 5. Real OAuth callback arrives while `_idle_preconnect` is STILL open!
            let mut real = TcpStream::connect(("127.0.0.1", port)).unwrap();
            real.write_all(
                b"GET /auth/callback?code=real_after_gauntlet&state=st_ok HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            )
            .unwrap();
            let mut real_resp = String::new();
            real.read_to_string(&mut real_resp).unwrap();
            assert!(real_resp.starts_with("HTTP/1.1 200 OK"), "got: {real_resp}");
            assert!(real_resp.contains("Signed in"));
        });

        let started = Instant::now();
        let captured = relay
            .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
            .unwrap();
        // Must NOT have blocked waiting for `_idle_preconnect` to hit its 5s read deadline!
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "relay stalled on idle preconnect: {:?}",
            started.elapsed()
        );
        client_handle.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/auth/callback?code=real_after_gauntlet&state=st_ok")
        );
    }

    #[test]
    fn loopback_relay_handles_post_redirects_form_post_and_large_browser_headers() {
        // Case A: 307/308 POST redirect with query params + >12 KiB Chrome cookies + >2 KiB OAuth code.
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let cancel = Cancellation::default();
        let long_code = format!("ac.1.{}", "A".repeat(2200));
        let long_code_clone = long_code.clone();
        let big_cookie = "c=".to_owned() + &"x".repeat(12 * 1024);

        let h1 = thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let req = format!(
                "POST /auth/callback?code={long_code_clone}&state=st_307 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {big_cookie}\r\nUser-Agent: Chrome/135.0\r\nContent-Length: 0\r\n\r\n"
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
        });

        let captured = relay
            .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
            .unwrap();
        h1.join().unwrap();
        assert_eq!(
            captured,
            format!("http://localhost:{port}/auth/callback?code={long_code}&state=st_307")
        );

        // Case B: POST application/x-www-form-urlencoded body (`response_mode=form_post`).
        let relay2 = LoopbackOAuthRelay::bind(0).unwrap();
        let port2 = relay2.port();
        let h2 = thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port2)).unwrap();
            let body = "code=form_post_code&state=st_form";
            let req = format!(
                "POST /auth/callback HTTP/1.1\r\nHost: 127.0.0.1:{port2}\r\nContent-Type: application/x-www-form-urlencoded; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
        });

        let captured2 = relay2
            .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
            .unwrap();
        h2.join().unwrap();
        assert_eq!(
            captured2,
            format!("http://localhost:{port2}/auth/callback?code=form_post_code&state=st_form")
        );
    }

    #[test]
    fn loopback_relay_accepts_ipv6_loopback_when_available_and_releases_port_on_cancel() {
        let relay = LoopbackOAuthRelay::bind(0).unwrap();
        let port = relay.port();
        let has_ipv6 = relay.listeners.len() > 1;
        let cancel = Cancellation::default();

        if has_ipv6 {
            let h = thread::spawn(move || {
                let mut s = TcpStream::connect(("::1", port)).unwrap();
                s.write_all(
                    b"GET /auth/callback?code=v6_ok&state=st_v6 HTTP/1.1\r\nHost: localhost\r\n\r\n",
                )
                .unwrap();
                let mut resp = String::new();
                s.read_to_string(&mut resp).unwrap();
                assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
            });
            let captured = relay
                .wait_for_callback_on_path(Some("/auth/callback"), Duration::from_secs(5), &cancel)
                .unwrap();
            h.join().unwrap();
            assert_eq!(
                captured,
                format!("http://localhost:{port}/auth/callback?code=v6_ok&state=st_v6")
            );
        } else {
            drop(relay);
        }

        // Verify cancel releases the exact port immediately so re-binding succeeds.
        let relay2 = LoopbackOAuthRelay::bind(0).unwrap();
        let port2 = relay2.port();
        let cancel2 = Cancellation::default();
        let cancel_trigger = cancel2.clone();
        let trigger_handle = thread::spawn(move || {
            // Keep an idle preconnect open while cancelling to prove worker teardown releases port.
            let _idle = TcpStream::connect(("127.0.0.1", port2)).ok();
            thread::sleep(Duration::from_millis(40));
            cancel_trigger.cancel();
        });
        let err = relay2
            .wait_for_callback(Duration::from_secs(5), &cancel2)
            .unwrap_err();
        trigger_handle.join().unwrap();
        assert_eq!(err, LoopbackRelayError::Cancelled);

        // Immediately re-binding the same port must succeed.
        let rebound = LoopbackOAuthRelay::bind(port2).expect("port must be released after cancel");
        assert_eq!(rebound.port(), port2);
    }

    #[test]
    fn loopback_oauth_returns_502_failure_page_when_vm_reports_still_logged_out() {
        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free_port = probe.local_addr().unwrap().port();
        drop(probe);

        let transport = MockTransport::new(vec![Ok(json!({
            "status": "failed",
            "agent_id": "codex",
            "auth_state": "needs_auth",
            "exit_code": 1
        }))]);
        let client = Client::new(transport);
        let start = CloudCliAuthStart {
            session_id: "sess-still-out".into(),
            agent_id: "codex".into(),
            auth_url: Some(format!(
                "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A{free_port}%2Fauth%2Fcallback"
            )),
            callback_port: Some(free_port),
            user_code: None,
            mode: "loopback".into(),
            expires_at: None,
        };
        let browser_response = Arc::new(Mutex::new(String::new()));
        let browser_response_clone = browser_response.clone();
        let handle_slot = Arc::new(Mutex::new(None));
        let handle_slot_clone = handle_slot.clone();

        let completed = complete_oauth_via_loopback(
            &client,
            "proj-1",
            CliAgentId::Codex,
            &start,
            Duration::from_secs(5),
            &Cancellation::default(),
            move |_url| {
                let handle = thread::spawn(move || {
                    // Wrong path first -> 404, relay keeps waiting.
                    let mut wrong = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    wrong
                        .write_all(b"GET /wrong HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                        .unwrap();
                    let mut wrong_resp = String::new();
                    let _ = wrong.read_to_string(&mut wrong_resp);
                    assert!(wrong_resp.starts_with("HTTP/1.1 404 Not Found"));

                    // Real callback path.
                    let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    stream
                        .write_all(b"GET /auth/callback?code=ok&state=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                        .unwrap();
                    let mut resp = String::new();
                    let _ = stream.read_to_string(&mut resp);
                    *browser_response_clone.lock().unwrap() = resp;
                });
                *handle_slot_clone.lock().unwrap() = Some(handle);
                Ok(())
            },
        )
        .unwrap();

        assert!(!completed.is_logged_in());
        if let Some(handle) = handle_slot.lock().unwrap().take() {
            handle.join().unwrap();
        }
        let resp = browser_response.lock().unwrap();
        assert!(resp.starts_with("HTTP/1.1 502 Bad Gateway"), "got: {resp}");
        assert!(resp.contains("Sign-in did not complete"));
    }

    #[test]
    fn issue_exec_ticket_posts_to_expected_route_and_builds_subprotocols() {
        let transport = MockTransport::new(vec![Ok(json!({
            "ticket": "payload.sig123",
            "protocol": "puppyone.agent-exec.v1",
            "ticket_protocol_prefix": "puppyone.agent-exec.ticket.",
            "expires_at": 1_900_000_000
        }))]);
        let client = Client::new(transport.clone());
        let issued = client.issue_exec_ticket("proj-42").unwrap();
        assert_eq!(issued.protocol, "puppyone.agent-exec.v1");
        assert_eq!(issued.expires_at, 1_900_000_000);
        assert_eq!(
            issued.subprotocols(),
            (
                "puppyone.agent-exec.v1".to_owned(),
                "puppyone.agent-exec.ticket.payload.sig123".to_owned(),
            )
        );
        let seen = transport.recorded.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, Method::POST);
        assert_eq!(seen[0].path, "/projects/proj-42/workbench/personal-agent/exec/ticket");
    }
}
