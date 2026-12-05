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
    net::{SocketAddr, TcpListener, TcpStream},
    sync::Arc,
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

/// Model capability descriptor advertised by `inspect_agent`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliModel {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub reasoning: Vec<String>,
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
    /// `logged_in | logged_out | not_installed`.
    #[serde(default)]
    pub auth_state: String,
    #[serde(default)]
    pub models: Vec<CloudCliModel>,
    #[serde(default)]
    pub modes: Vec<String>,
}

impl DiscoveredCloudCliAgent {
    pub fn is_logged_in(&self) -> bool {
        self.installed && self.auth_state == "logged_in"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct DiscoverAgentsResponse {
    #[serde(default)]
    pub agents: Vec<DiscoveredCloudCliAgent>,
}

/// Headless PKCE OAuth challenge initiated inside the caller's Personal Agent VM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct CloudCliAuthStart {
    pub session_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub auth_url: Option<String>,
    #[serde(default)]
    pub callback_port: Option<u16>,
    /// `loopback_relay | code_paste`.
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
    pub exit_code: Option<i32>,
}

impl CloudCliAuthComplete {
    pub fn is_logged_in(&self) -> bool {
        self.status == "logged_in" || self.auth_state == "logged_in"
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
        matches!(error, Error::Status(404 | 405))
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
        let path = format!(
            "/projects/{}/workbench/personal-agent/agents/{}/auth/start",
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
        services::decode(value, "personal agent auth start")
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
    "<h1>Authorization received</h1>",
    "<p>Returning credentials to your personal Cloud Agent VM. You may close this tab and return to PuppyOne.</p>",
    "</div></body></html>"
);

/// Short-lived local HTTP listener bound strictly to `127.0.0.1:<port>` that
/// captures the browser's OAuth redirect (`GET /callback?code=...&state=...`)
/// so the desktop client can relay it into the user's remote Personal Agent VM.
pub struct LoopbackOAuthRelay {
    listener: TcpListener,
    port: u16,
}

impl LoopbackOAuthRelay {
    /// Bind exclusively on `127.0.0.1:<port>` (never wildcard `0.0.0.0`).
    /// Pass `port = 0` to let the OS assign an ephemeral loopback port (tests).
    pub fn bind(port: u16) -> std::result::Result<Self, LoopbackRelayError> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener =
            TcpListener::bind(addr).map_err(|e| LoopbackRelayError::BindFailed(e.to_string()))?;
        let actual_port = listener
            .local_addr()
            .map_err(|e| LoopbackRelayError::BindFailed(e.to_string()))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| LoopbackRelayError::Io(e.to_string()))?;
        Ok(Self {
            listener,
            port: actual_port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Block until a non-favicon GET callback arrives, `timeout` expires, or
    /// `cancel` is triggered. Returns the exact `http://localhost:<port><target>`
    /// URL suitable for `Client::complete_auth`.
    pub fn wait_for_callback(
        self,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> std::result::Result<String, LoopbackRelayError> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.is_cancelled() {
                return Err(LoopbackRelayError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(LoopbackRelayError::TimedOut);
            }
            match self.listener.accept() {
                Ok((mut stream, _peer)) => {
                    if let Some(callback_url) = handle_loopback_connection(&mut stream, self.port)?
                    {
                        return Ok(callback_url);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(err) => return Err(LoopbackRelayError::Io(err.to_string())),
            }
        }
    }
}

const MAX_LOOPBACK_REQUEST_BYTES: usize = 8192;
const LOOPBACK_READ_DEADLINE: Duration = Duration::from_secs(5);

fn read_request_line(stream: &mut TcpStream) -> std::result::Result<Option<String>, LoopbackRelayError> {
    let deadline = Instant::now() + LOOPBACK_READ_DEADLINE;
    let mut accumulated = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(LoopbackRelayError::TimedOut);
        }
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut chunk) {
            Ok(0) => {
                if accumulated.is_empty() {
                    return Ok(None);
                }
                return Err(LoopbackRelayError::MalformedRequest);
            }
            Ok(n) => {
                accumulated.extend_from_slice(&chunk[..n]);
                if let Some(pos) = accumulated.iter().position(|&b| b == b'\n') {
                    let line = String::from_utf8_lossy(&accumulated[..pos])
                        .trim_end_matches('\r')
                        .to_owned();
                    return Ok(Some(line));
                }
                if accumulated.len() >= MAX_LOOPBACK_REQUEST_BYTES {
                    return Err(LoopbackRelayError::MalformedRequest);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(LoopbackRelayError::TimedOut);
            }
            Err(err) => return Err(LoopbackRelayError::Io(err.to_string())),
        }
    }
}

fn handle_loopback_connection(
    stream: &mut TcpStream,
    port: u16,
) -> std::result::Result<Option<String>, LoopbackRelayError> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Some(first_line) = read_request_line(stream)? else {
        return Ok(None);
    };
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    if method != "GET" || !target.starts_with('/') {
        let _ = write_http_response(stream, "400 Bad Request", "text/plain; charset=utf-8", "Bad request");
        return Err(LoopbackRelayError::MalformedRequest);
    }

    // Browsers routinely probe `/favicon.ico`; answer 204 and keep waiting.
    if target == "/favicon.ico" || target.starts_with("/favicon.ico?") {
        let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        return Ok(None);
    }

    let _ = write_http_response(
        stream,
        "200 OK",
        "text/html; charset=utf-8",
        OAUTH_SUCCESS_HTML,
    );
    Ok(Some(format!("http://localhost:{port}{target}")))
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
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

/// Errors returned by the end-to-end loopback OAuth flow helper.
#[derive(Clone, Debug, PartialEq)]
pub enum OAuthFlowError {
    MissingAuthUrl,
    UnsupportedMode(String),
    Relay(LoopbackRelayError),
    BrowserOpen(String),
    Api(Error),
}

/// Full local-browser PKCE OAuth handoff for a remote Personal BYO Agent VM:
/// 1. Binds `127.0.0.1:<callback_port>` before opening the browser (zero race).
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

    let relay = LoopbackOAuthRelay::bind(port).map_err(OAuthFlowError::Relay)?;
    open_browser(auth_url).map_err(OAuthFlowError::BrowserOpen)?;
    let callback_url = relay
        .wait_for_callback(timeout, cancel)
        .map_err(OAuthFlowError::Relay)?;

    client
        .complete_auth(
            project_id,
            agent_id,
            &CloudCliAuthCallbackRequest {
                session_id: start.session_id.clone(),
                callback_url: Some(callback_url),
                code: None,
            },
        )
        .map_err(OAuthFlowError::Api)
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
            assert!(cb_resp.contains("Authorization received"));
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
}
