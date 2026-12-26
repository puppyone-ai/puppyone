//! Authenticated Cloud client for the cross-machine session status plane (P3/P4/P5).
//!
//! Talks strictly to `/hosts/devices/{device}/sessions/{status,snapshot}`,
//! `/hosts/statuses`, and `/hosts/statuses/stream` (SSE) through `cloud::auth::Broker`.
//! Never sends titles, filesystem paths, prompts, or conversation content.
use super::identity::{CLIENT_PREFIX, DeviceIdentity, Keychain};
use po_transport::profile::state_dir;
use crate::cloud::auth::{
    Broker, Cancellation, Error as AuthError, StreamEvent,
    model::{ApiRequest, Binding},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// Coarse cross-machine session status (including `unknown` when Host is offline
/// and `app_not_running` when Host is online but the desktop Window is closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteSessionState {
    Running,
    NeedsApproval,
    NeedsAnswer,
    Finished,
    Failed,
    Closed,
    Unknown,
    AppNotRunning,
}

impl RemoteSessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::NeedsApproval => "needs_approval",
            Self::NeedsAnswer => "needs_answer",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Closed => "closed",
            Self::Unknown => "unknown",
            Self::AppNotRunning => "app_not_running",
        }
    }

    pub const fn needs_attention(self) -> bool {
        matches!(self, Self::NeedsApproval | Self::NeedsAnswer)
    }
}

/// Wire payload for `POST /hosts/devices/{device}/sessions/status` and snapshot entries.
/// Deliberately contains ZERO titles, paths, prompts, or content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatusPayload {
    pub folder_id: String,
    pub session_id: String,
    pub state: RemoteSessionState,
    pub generation: u64,
    pub revision: u64,
    pub occurred_at: String,
}

/// One remote session entry returned by `GET /hosts/statuses`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RemoteSessionStatus {
    pub folder_id: String,
    pub session_id: String,
    pub state: RemoteSessionState,
    #[serde(default)]
    pub generation: u64,
    pub revision: u64,
    #[serde(default)]
    pub occurred_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// One device entry returned by `GET /hosts/statuses`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RemoteDeviceStatuses {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub window_online: bool,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    pub sessions: Vec<RemoteSessionStatus>,
}

/// Event decoded from `GET /hosts/statuses/stream` (SSE).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerStatusStreamEvent {
    Status {
        device_id: String,
        folder_id: String,
        session_id: String,
        state: RemoteSessionState,
        generation: u64,
        revision: u64,
        occurred_at: String,
    },
    Device {
        device_id: String,
        online: bool,
        window_online: Option<bool>,
        occurred_at: String,
    },
}

fn identity_for_binding(binding: &Binding) -> DeviceIdentity {
    let dir = state_dir(&crate::platform::paths::server_data_dir());
    DeviceIdentity::personal(&dir, Box::new(Keychain), binding.environment.api())
}

pub(super) fn client_identity(broker: &Broker, binding: &Binding) -> DeviceIdentity {
    DeviceIdentity::new(
        broker
            .computer_profile()
            .map(Path::to_path_buf)
            .unwrap_or_else(crate::platform::paths::data_dir)
            .join("client-access")
            .join("identity.json"),
        Box::new(Keychain),
        binding.environment.api(),
    )
}

fn client_scope(scope: &str) -> bool {
    matches!(scope, "ssh-certificate" | "tunnel" | "screen" | "statuses" | "statuses-stream" | "revoke-client")
}

/// A caller never registers a Host. Only Host operations use its existing credential.
///
/// Once the Cloud has said this computer was removed from the account
/// (`device_revoked`) or its sign-in was retired with it (`session_revoked`),
/// nothing more is sent for this sign-in: the app does not quietly register
/// itself again as a "new" computer. A new sign-in clears the session
/// refusal, but replacing a revoked key requires explicit consent here.
pub fn caller_headers_for_account(
    broker: &Arc<Broker>,
    binding: &Binding,
    scope: &str,
    target: &str,
    cancel: &Cancellation,
) -> Result<Vec<(String, String)>, AuthError> {
    if is_removed(binding) {
        return Err(removed_error("session_revoked"));
    }
    if !client_scope(scope) {
        let identity = identity_for_binding(binding);
        let owner = identity
            .existing_for(&binding.user)
            .ok_or(AuthError::Unavailable)?;
        return identity
            .caller_proof_headers(&owner, scope, target)
            .map_err(|_| AuthError::Unavailable);
    }
    let identity = client_identity(broker, binding);
    if identity.retired(&binding.user) {
        return Err(removed_error("device_revoked"));
    }
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os @ ("ios" | "android" | "linux") => os,
        _ => return Err(AuthError::Unsupported),
    };
    let name = crate::platform::environment::hostname();
    let name = if name.trim().is_empty() { "PuppyOne" } else { &name };
    let cli_name = broker.computer_profile().map(|_| format!("{name} (Computer CLI)"));
    let name = cli_name.as_deref().unwrap_or(name);
    let mut refused = None;
    let owner = identity.register_client(&binding.user, name, platform, |body| {
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: "/hosts/clients".into(),
            query: vec![],
            body: Some(body),
        };
        let result = broker.request_scoped(binding, &request, cancel).and_then(|reply| {
            reply["client_id"].as_str().filter(|id| {
                uuid::Uuid::parse_str(id).is_ok_and(|id| !id.is_nil())
            }).map(str::to_owned).ok_or(AuthError::InvalidResponse)
        });
        result.map_err(|error| {
            refused = Some(error);
            "Client registration failed.".to_owned()
        })
    }).map_err(|_| {
        let error = refused.unwrap_or(AuthError::SecureStorage);
        note_caller_refusal(binding, &error);
        error
    })?;
    identity
        .client_proof_headers(&owner, scope, target)
        .map_err(|_| AuthError::SecureStorage)
}

/// `device_revoked` / `session_revoked`, when the Cloud refused for one of them.
pub fn removal_code(error: &AuthError) -> Option<&'static str> {
    match error {
        AuthError::Response(403, Some(code), _)
            if matches!(*code, "device_revoked" | "session_revoked") =>
        {
            Some(*code)
        }
        _ => None,
    }
}

fn removed_error(code: &'static str) -> AuthError {
    AuthError::Response(403, Some(code), Default::default())
}

/// Different broker instances can reuse the same epoch. Never transfer a
/// refusal to another login, even for the same person on the same service.
type RefusedLogin = (String, String, uuid::Uuid, u64);
static REMOVED: std::sync::Mutex<Vec<RefusedLogin>> = std::sync::Mutex::new(Vec::new());

fn removal_key(binding: &Binding) -> RefusedLogin {
    (
        binding.environment.api().to_owned(),
        binding.user.clone(),
        binding.instance,
        binding.epoch,
    )
}

pub fn is_removed(binding: &Binding) -> bool {
    let key = removal_key(binding);
    REMOVED
        .lock()
        .map(|removed| removed.contains(&key))
        .unwrap_or(false)
}

/// A late response for an old key must never forget a newer registration.
pub(super) fn note_signed_refusal(
    broker: &Broker,
    binding: &Binding,
    headers: &[(String, String)],
    error: &AuthError,
) {
    if removal_code(error) == Some("device_revoked")
        && let Some((_, device)) = headers
            .iter()
            .find(|(key, _)| key == super::identity::CALLER_DEVICE_HEADER)
    {
        let (identity, id) = match device.strip_prefix(CLIENT_PREFIX) {
            Some(id) => (client_identity(broker, binding), id),
            None => (identity_for_binding(binding), device.as_str()),
        };
        if let Some(owner) = identity.existing_for(&binding.user) {
            if owner.device_id != id {
                return;
            }
            identity.forget(&owner);
        }
    }
    note_caller_refusal(binding, error);
}

/// Refusals retire only this exact broker login. Network errors remain retryable.
pub fn note_caller_refusal(binding: &Binding, error: &AuthError) {
    if removal_code(error).is_none() {
        return;
    }
    if let Ok(mut removed) = REMOVED.lock() {
        let key = removal_key(binding);
        if !removed.contains(&key) {
            // Bounded: one entry per sign-in that was refused in this process.
            if removed.len() >= 64 {
                removed.remove(0);
            }
            removed.push(key);
        }
    }
}

/// Returns a strictly monotonic generation counter persisted under `dir`, so
/// every PuppyOne Window restart increments `generation` even when in-memory
/// session `revision` counters restart from 0.
pub fn next_status_generation(dir: &Path) -> u64 {
    let path = dir.join("status-generation.txt");
    let current = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let next = current.saturating_add(1).max(1);
    let _ = std::fs::create_dir_all(dir);
    let _ = super::identity::save_private(&path, format!("{next}\n").as_bytes());
    next
}

/// Reports a single opaque status transition for one of this user's active devices.
pub fn report_session_status(
    broker: &Arc<Broker>,
    binding: &Binding,
    device_id: &str,
    payload: &SessionStatusPayload,
    cancel: &Cancellation,
) -> Result<Value, AuthError> {
    let headers = caller_headers_for_account(broker, binding, "session-status", device_id, cancel)?;
    let body = serde_json::to_value(payload).map_err(|_| AuthError::InvalidResponse)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::POST,
        path: format!("/hosts/devices/{device_id}/sessions/status"),
        query: vec![],
        body: Some(body),
    };
    let result = broker.request_scoped_with_headers(binding, &request, &headers, cancel);
    if let Err(ref err) = result {
        note_signed_refusal(broker, binding, &headers, err);
    }
    result
}

/// Reports a full or partial snapshot of active shared-agent sessions on `device_id`.
pub fn report_session_snapshot(
    broker: &Arc<Broker>,
    binding: &Binding,
    device_id: &str,
    complete: bool,
    sessions: &[SessionStatusPayload],
    cancel: &Cancellation,
) -> Result<Value, AuthError> {
    let headers =
        caller_headers_for_account(broker, binding, "session-snapshot", device_id, cancel)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::PUT,
        path: format!("/hosts/devices/{device_id}/sessions/snapshot"),
        query: vec![],
        body: Some(json!({
            "complete": complete,
            "sessions": sessions,
        })),
    };
    let result = broker.request_scoped_with_headers(binding, &request, &headers, cancel);
    if let Err(ref err) = result {
        note_signed_refusal(broker, binding, &headers, err);
    }
    result
}

/// Renews this desktop Window's 30-second liveness lease (`PUT .../window/heartbeat`).
pub fn renew_window_heartbeat(
    broker: &Arc<Broker>,
    binding: &Binding,
    device_id: &str,
    lease_seconds: u32,
    cancel: &Cancellation,
) -> Result<Value, AuthError> {
    let headers =
        caller_headers_for_account(broker, binding, "window-heartbeat", device_id, cancel)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::PUT,
        path: format!("/hosts/devices/{device_id}/window/heartbeat"),
        query: vec![],
        body: Some(json!({ "lease_seconds": lease_seconds })),
    };
    let result = broker.request_scoped_with_headers(binding, &request, &headers, cancel);
    if let Err(ref err) = result {
        note_signed_refusal(broker, binding, &headers, err);
    }
    result
}

/// Immediately marks this desktop Window offline on graceful exit (`DELETE .../window/heartbeat`).
pub fn close_window_heartbeat(
    broker: &Arc<Broker>,
    binding: &Binding,
    device_id: &str,
    cancel: &Cancellation,
) -> Result<Value, AuthError> {
    let headers = caller_headers_for_account(broker, binding, "window-offline", device_id, cancel)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::DELETE,
        path: format!("/hosts/devices/{device_id}/window/heartbeat"),
        query: vec![],
        body: None,
    };
    broker.request_scoped_with_headers(binding, &request, &headers, cancel)
}

/// Reads all non-revoked devices and their session statuses (`unknown` / `app_not_running`).
pub fn fetch_statuses(
    broker: &Arc<Broker>,
    binding: &Binding,
    cancel: &Cancellation,
) -> Result<Vec<RemoteDeviceStatuses>, AuthError> {
    let headers = caller_headers_for_account(broker, binding, "statuses", "*", cancel)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::GET,
        path: "/hosts/statuses".into(),
        query: vec![],
        body: None,
    };
    let result = broker.request_scoped_with_headers(binding, &request, &headers, cancel);
    if let Err(ref err) = result {
        note_signed_refusal(broker, binding, &headers, err);
    }
    let value = result?;
    parse_statuses_response(&value).ok_or(AuthError::InvalidResponse)
}

pub fn parse_statuses_response(value: &Value) -> Option<Vec<RemoteDeviceStatuses>> {
    let devices = value.get("devices")?.as_array()?;
    let mut out = Vec::with_capacity(devices.len());
    for item in devices {
        if item["id"].as_str().is_none_or(str::is_empty) {
            continue;
        }
        // Never replace an identified device's inventory with a malformed one.
        let mut dev = serde_json::from_value::<RemoteDeviceStatuses>(item.clone()).ok()?;
        dev.id = dev.id.to_lowercase();
        for session in &mut dev.sessions {
            session.folder_id = session.folder_id.to_lowercase();
        }
        out.push(dev);
    }
    Some(out)
}

/// Incremental SSE frame parser for `GET /hosts/statuses/stream`.
#[derive(Default)]
pub struct SseStatusParser {
    buffer: Vec<u8>,
    event_name: Option<String>,
    data_lines: Vec<String>,
}

impl SseStatusParser {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<ServerStatusStreamEvent> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(pos) = self.buffer.iter().position(|&b| b == b'\n') {
            let mut line = self.buffer.drain(..=pos).collect::<Vec<u8>>();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let Ok(text) = std::str::from_utf8(&line) else {
                self.event_name = None;
                self.data_lines.clear();
                continue;
            };
            if text.is_empty() {
                if let Some(ev) = self.flush_event() {
                    events.push(ev);
                }
            } else if text.starts_with(':') {
                // Keepalive / connected comment.
            } else if let Some(rest) = text.strip_prefix("event:") {
                self.event_name = Some(rest.trim().to_owned());
            } else if let Some(rest) = text.strip_prefix("data:") {
                self.data_lines
                    .push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
            }
        }
        events
    }

    fn flush_event(&mut self) -> Option<ServerStatusStreamEvent> {
        let name = self.event_name.take()?;
        let payload_text = self.data_lines.join("\n");
        self.data_lines.clear();
        if payload_text.trim().is_empty() {
            return None;
        }
        let value: Value = serde_json::from_str(&payload_text).ok()?;
        match name.as_str() {
            "status" => {
                #[derive(Deserialize)]
                struct RawStatus {
                    device_id: String,
                    folder_id: String,
                    session_id: String,
                    state: RemoteSessionState,
                    #[serde(default)]
                    generation: u64,
                    revision: u64,
                    #[serde(default)]
                    occurred_at: String,
                }
                let raw: RawStatus = serde_json::from_value(value).ok()?;
                Some(ServerStatusStreamEvent::Status {
                    device_id: raw.device_id.to_lowercase(),
                    folder_id: raw.folder_id.to_lowercase(),
                    session_id: raw.session_id,
                    state: raw.state,
                    generation: raw.generation,
                    revision: raw.revision,
                    occurred_at: raw.occurred_at,
                })
            }
            "device" => {
                #[derive(Deserialize)]
                struct RawDevice {
                    device_id: String,
                    online: bool,
                    #[serde(default)]
                    window_online: Option<bool>,
                    #[serde(default)]
                    occurred_at: String,
                }
                let raw: RawDevice = serde_json::from_value(value).ok()?;
                Some(ServerStatusStreamEvent::Device {
                    device_id: raw.device_id.to_lowercase(),
                    online: raw.online,
                    window_online: raw.window_online,
                    occurred_at: raw.occurred_at,
                })
            }
            _ => None,
        }
    }
}

/// Streams `status` and `device` SSE events from `GET /hosts/statuses/stream`
/// until `cancel` is triggered, the stream closes, or `on_event` returns `false`.
pub fn stream_status_events(
    broker: &Arc<Broker>,
    binding: &Binding,
    cancel: &Cancellation,
    on_connected: impl FnMut() + Send,
    on_event: impl FnMut(ServerStatusStreamEvent) -> bool + Send,
) -> Result<(), AuthError> {
    let headers = caller_headers_for_account(broker, binding, "statuses-stream", "*", cancel)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::GET,
        path: "/hosts/statuses/stream".into(),
        query: vec![],
        body: None,
    };
    let mut sink = status_stream_sink(on_connected, on_event);
    let result = broker.stream_with_headers(binding, &request, &headers, cancel, &mut sink);
    if let Err(ref err) = result {
        note_signed_refusal(broker, binding, &headers, err);
    }
    result
}

fn status_stream_sink(
    mut on_connected: impl FnMut() + Send,
    mut on_event: impl FnMut(ServerStatusStreamEvent) -> bool + Send,
) -> impl FnMut(StreamEvent<'_>) -> Result<(), AuthError> + Send {
    let mut parser = SseStatusParser::default();
    move |event| {
        match event {
            // The HTTP runtime is driving this callback. Reconcile via the
            // blocking broker before dispatching subsequent device events.
            StreamEvent::Connected => tokio::task::block_in_place(&mut on_connected),
            StreamEvent::Data(bytes) => {
                for parsed in parser.push(bytes) {
                    if !on_event(parsed) {
                        return Err(AuthError::Cancelled);
                    }
                }
            }
            StreamEvent::Reservation(_) => {}
        }
        Ok(())
    }
}

/// Validates opaque session IDs before reporting to the Cloud status plane
/// (no `/`, spaces, or path components — §9 #6).
pub fn is_safe_opaque_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'-'))
}

/// Provider-neutral local session status observation fed into [`StatusReporterCore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSessionObservation {
    pub session_id: String,
    pub workspace_root: std::path::PathBuf,
    pub state: RemoteSessionState,
    pub revision: u64,
    pub occurred_at: String,
}

/// Transport seam for [`StatusReporterCore`] (production uses `Broker`, tests use a fake).
pub trait StatusTransport: Send + Sync {
    fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String>;
    fn send_snapshot(
        &self,
        device_id: &str,
        complete: bool,
        sessions: &[SessionStatusPayload],
    ) -> Result<(), String>;
}

/// Pure, testable P4 + P6 status reporting engine for Machine A's Window:
/// - Filters strictly to active shared-with-agent folders (including verified personal Home);
/// - Deduplicates repeated streaming commits while coarse state is unchanged;
/// - Keeps reported revisions strictly monotonic;
/// - Tracks reconnect/failure recovery so a full `complete: true` snapshot reconciles state.
pub struct StatusReporterCore {
    generation: u64,
    last_sent: std::collections::HashMap<String, (String, String, RemoteSessionState, u64)>,
    needs_snapshot: bool,
}

impl Default for StatusReporterCore {
    fn default() -> Self {
        Self::new()
    }
}

impl StatusReporterCore {
    pub fn new() -> Self {
        Self::with_generation(1)
    }

    pub fn with_generation(generation: u64) -> Self {
        Self {
            generation,
            last_sent: std::collections::HashMap::new(),
            needs_snapshot: true,
        }
    }

    pub fn needs_snapshot(&self) -> bool {
        self.needs_snapshot
    }

    pub fn mark_needs_snapshot(&mut self) {
        self.needs_snapshot = true;
    }

    /// Processes one local session observation. Only calls `transport.send_status`
    /// when the session lies inside a shared-with-agent folder and its coarse
    /// state meaningfully transitioned.
    pub fn handle_observation<F>(
        &mut self,
        obs: &LocalSessionObservation,
        resolve_folder: F,
        transport: &dyn StatusTransport,
    ) -> bool
    where
        F: Fn(&std::path::Path) -> Option<(String, String)>,
    {
        if !is_safe_opaque_session_id(&obs.session_id) {
            return false;
        }
        if obs.state == RemoteSessionState::Closed {
            let Some((device_id, folder_id, _, prev_rev)) = self.last_sent.remove(&obs.session_id)
            else {
                return false;
            };
            let payload = SessionStatusPayload {
                folder_id,
                session_id: obs.session_id.clone(),
                state: RemoteSessionState::Closed,
                generation: self.generation,
                revision: obs.revision.max(prev_rev.saturating_add(1)),
                occurred_at: obs.occurred_at.clone(),
            };
            if transport.send_status(&device_id, &payload).is_err() {
                self.needs_snapshot = true;
                return false;
            }
            return true;
        }

        if matches!(
            obs.state,
            RemoteSessionState::Unknown | RemoteSessionState::AppNotRunning
        ) {
            return false;
        }

        let Some((device_id, folder_id)) = resolve_folder(&obs.workspace_root) else {
            // Session is outside shared-with-agent folders.
            // If it was previously reported before the folder was unshared, clear it.
            if let Some((prev_device, prev_folder, _, prev_rev)) =
                self.last_sent.remove(&obs.session_id)
            {
                let payload = SessionStatusPayload {
                    folder_id: prev_folder,
                    session_id: obs.session_id.clone(),
                    state: RemoteSessionState::Closed,
                    generation: self.generation,
                    revision: obs.revision.max(prev_rev.saturating_add(1)),
                    occurred_at: obs.occurred_at.clone(),
                };
                if transport.send_status(&prev_device, &payload).is_err() {
                    self.needs_snapshot = true;
                }
            }
            return false;
        };

        if let Some((prev_dev, prev_folder, prev_state, _prev_rev)) =
            self.last_sent.get(&obs.session_id)
            && prev_dev == &device_id
            && prev_folder == &folder_id
            && *prev_state == obs.state
        {
            return false;
        }

        let next_rev = match self.last_sent.get(&obs.session_id) {
            Some((_, _, _, prev_rev)) => obs.revision.max(prev_rev.saturating_add(1)),
            None => obs.revision,
        };
        let payload = SessionStatusPayload {
            folder_id: folder_id.clone(),
            session_id: obs.session_id.clone(),
            state: obs.state,
            generation: self.generation,
            revision: next_rev,
            occurred_at: obs.occurred_at.clone(),
        };
        if transport.send_status(&device_id, &payload).is_err() {
            self.needs_snapshot = true;
            return false;
        }
        self.last_sent.insert(
            obs.session_id.clone(),
            (device_id, folder_id, obs.state, next_rev),
        );
        true
    }

    /// Sends a full `complete: true` snapshot for `device_id` containing ONLY
    /// live sessions located inside shared-with-agent folders.
    pub fn send_full_snapshot<F>(
        &mut self,
        device_id: &str,
        observations: &[LocalSessionObservation],
        resolve_folder: F,
        transport: &dyn StatusTransport,
    ) -> bool
    where
        F: Fn(&std::path::Path) -> Option<(String, String)>,
    {
        let mut entries = Vec::new();
        let mut next_sent = std::collections::HashMap::new();
        for obs in observations {
            if !is_safe_opaque_session_id(&obs.session_id)
                || matches!(
                    obs.state,
                    RemoteSessionState::Closed
                        | RemoteSessionState::Unknown
                        | RemoteSessionState::AppNotRunning
                )
            {
                continue;
            }
            let Some((resolved_device, folder_id)) = resolve_folder(&obs.workspace_root) else {
                continue;
            };
            if resolved_device != device_id {
                continue;
            }
            let rev = match self.last_sent.get(&obs.session_id) {
                Some((_, _, prev_state, prev_rev)) if *prev_state != obs.state => {
                    obs.revision.max(prev_rev.saturating_add(1))
                }
                Some((_, _, _, prev_rev)) => obs.revision.max(*prev_rev),
                None => obs.revision,
            };
            entries.push(SessionStatusPayload {
                folder_id: folder_id.clone(),
                session_id: obs.session_id.clone(),
                state: obs.state,
                generation: self.generation,
                revision: rev,
                occurred_at: obs.occurred_at.clone(),
            });
            next_sent.insert(
                obs.session_id.clone(),
                (resolved_device, folder_id, obs.state, rev),
            );
        }
        if transport.send_snapshot(device_id, true, &entries).is_err() {
            self.needs_snapshot = true;
            return false;
        }
        self.last_sent = next_sent;
        self.needs_snapshot = false;
        true
    }
}

/// Stored per-session state on Machine B (combined from P3 Cloud statuses +
/// lazily fetched Channel 1 session titles).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSessionEntry {
    pub device_id: String,
    pub folder_id: String,
    pub session_id: String,
    pub state: RemoteSessionState,
    pub generation: u64,
    pub revision: u64,
    pub occurred_at: String,
    /// Loaded lazily over Channel 1 only when the user opens this session; NEVER
    /// sent to or read from the Cloud backend.
    pub title: Option<String>,
}

/// Stored per-device status snapshot on Machine B.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDeviceEntry {
    pub device_id: String,
    pub name: String,
    pub platform: String,
    pub online: bool,
    pub window_online: bool,
    pub last_seen_at: Option<String>,
    /// Presence and individual SSE events can arrive before the first inventory.
    pub inventory_loaded: bool,
    pub sessions: std::collections::HashMap<String, RemoteSessionEntry>,
}

/// System notification emitted by [`RemoteStatusStore`] strictly for
/// `needs_approval` / `needs_answer` transitions on unmuted remote computers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusNotification {
    pub device_id: String,
    pub device_name: String,
    pub folder_id: String,
    pub session_id: String,
    pub state: RemoteSessionState,
    pub title: Option<String>,
}

/// Pure, testable Machine B state store for P3/P5 remote session statuses:
/// - Reconciles `GET /hosts/statuses` and live SSE `status` / `device` frames
///   strictly by monotonic `revision`;
/// - Preserves offline devices' sessions as `Unknown` without deleting them;
/// - Emits OS notifications ONLY for `NeedsApproval` / `NeedsAnswer` (respecting
///   per-computer mute toggles);
/// - Marks unread ONLY on normal `active -> Finished` transitions when the
///   session is not currently shown.
#[derive(Default, Clone, Debug)]
pub struct RemoteStatusStore {
    devices: std::collections::HashMap<String, RemoteDeviceEntry>,
    muted_devices: std::collections::HashSet<String>,
    unread: std::collections::HashSet<(String, String)>,
    active_session: Option<(String, String)>,
}

impl RemoteStatusStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn devices(&self) -> &std::collections::HashMap<String, RemoteDeviceEntry> {
        &self.devices
    }

    pub fn device(&self, device_id: &str) -> Option<&RemoteDeviceEntry> {
        self.devices.get(&device_id.to_lowercase())
    }

    pub fn session(&self, device_id: &str, session_id: &str) -> Option<&RemoteSessionEntry> {
        self.device(device_id)?.sessions.get(session_id)
    }

    pub fn is_unread(&self, device_id: &str, session_id: &str) -> bool {
        self.unread
            .contains(&(device_id.to_lowercase(), session_id.to_owned()))
    }

    pub fn is_device_muted(&self, device_id: &str) -> bool {
        self.muted_devices.contains(&device_id.to_lowercase())
    }

    pub fn toggle_device_muted(&mut self, device_id: &str) -> bool {
        let key = device_id.to_lowercase();
        if self.muted_devices.remove(&key) {
            false
        } else {
            self.muted_devices.insert(key);
            true
        }
    }

    pub fn set_device_muted(&mut self, device_id: &str, muted: bool) {
        let key = device_id.to_lowercase();
        if muted {
            self.muted_devices.insert(key);
        } else {
            self.muted_devices.remove(&key);
        }
    }

    pub fn set_active_session(&mut self, active: Option<(String, String)>) {
        self.active_session = active.map(|(d, s)| (d.to_lowercase(), s));
        if let Some(ref key) = self.active_session {
            self.unread.remove(key);
        }
    }

    pub fn mark_seen(&mut self, device_id: &str, session_id: &str) {
        self.unread
            .remove(&(device_id.to_lowercase(), session_id.to_owned()));
    }

    /// The first status snapshot may precede discovery. Transfer only the
    /// current registration, never merge inventories from two grants.
    pub fn bind_registration(&mut self, registration: &str, device: &str) -> bool {
        if registration == device {
            return false;
        }
        let Some(mut entry) = self.devices.remove(registration) else {
            return false;
        };
        entry.device_id = device.to_owned();
        self.devices.entry(device.to_owned()).or_insert(entry);
        if self.muted_devices.remove(registration) {
            self.muted_devices.insert(device.to_owned());
        }
        if let Some((id, _)) = &mut self.active_session
            && id == registration
        {
            *id = device.to_owned();
        }
        self.unread = self
            .unread
            .drain()
            .map(|(id, session)| {
                (
                    if id == registration {
                        device.to_owned()
                    } else {
                        id
                    },
                    session,
                )
            })
            .collect();
        true
    }

    /// Late local identity discovery must also remove any early snapshot.
    pub fn remove_device(&mut self, device: &str) -> bool {
        let id = device.to_ascii_lowercase();
        self.unread.retain(|(device, _)| device != &id);
        if self
            .active_session
            .as_ref()
            .is_some_and(|(device, _)| device == &id)
        {
            self.active_session = None;
        }
        self.devices.remove(&id).is_some()
    }

    pub fn clear(&mut self) {
        self.devices.clear();
        self.unread.clear();
        self.active_session = None;
    }

    /// Merges lazily fetched Channel 1 session titles for `(device_id, folder_id)`.
    pub fn merge_titles(&mut self, device_id: &str, titles: &[(String, String)]) -> bool {
        let key = device_id.to_lowercase();
        let Some(dev) = self.devices.get_mut(&key) else {
            return false;
        };
        let mut changed = false;
        for (session_id, title) in titles {
            let trimmed = title.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(entry) = dev.sessions.get_mut(session_id)
                && entry.title.as_deref() != Some(trimmed)
            {
                entry.title = Some(trimmed.to_owned());
                changed = true;
            }
        }
        changed
    }

    /// Reconciles a full `GET /hosts/statuses` snapshot (initial load, SSE
    /// reconnect, or window foreground activation).
    pub fn apply_reconcile(
        &mut self,
        own_device_id: Option<&str>,
        devices: Vec<RemoteDeviceStatuses>,
    ) -> Vec<StatusNotification> {
        let own = own_device_id.map(str::to_lowercase);
        let mut notifications = Vec::new();
        let mut seen_devices = std::collections::HashSet::new();

        for dev in devices {
            let dev_id = dev.id.to_lowercase();
            if own.as_deref() == Some(dev_id.as_str()) {
                continue;
            }
            seen_devices.insert(dev_id.clone());
            let prev_sessions = self
                .devices
                .get(&dev_id)
                .map(|d| d.sessions.clone())
                .unwrap_or_default();

            let mut next_sessions = std::collections::HashMap::new();
            for s in dev.sessions {
                let prev = prev_sessions.get(&s.session_id);
                let title = prev.and_then(|p| p.title.clone());
                let (state, generation, revision, occurred_at) = match prev {
                    Some(existing)
                        if matches!(
                            s.state,
                            RemoteSessionState::Unknown | RemoteSessionState::AppNotRunning
                        ) =>
                    {
                        // Offline Host (Unknown) or closed Window (AppNotRunning):
                        // project the liveness state while keeping the highest (gen, rev).
                        let (generation, rev) = (existing.generation, existing.revision)
                            .max((s.generation, s.revision));
                        (
                            s.state,
                            generation,
                            rev,
                            if s.occurred_at.is_empty() {
                                existing.occurred_at.clone()
                            } else {
                                s.occurred_at
                            },
                        )
                    }
                    Some(existing)
                        if (s.generation, s.revision)
                            < (existing.generation, existing.revision) =>
                    {
                        (
                            existing.state,
                            existing.generation,
                            existing.revision,
                            existing.occurred_at.clone(),
                        )
                    }
                    _ => (s.state, s.generation, s.revision, s.occurred_at),
                };

                let prev_state = prev.map(|p| p.state);
                self.record_transition(
                    &dev_id,
                    &dev.name,
                    &s.folder_id,
                    &s.session_id,
                    prev_state,
                    state,
                    title.clone(),
                    &mut notifications,
                );

                next_sessions.insert(
                    s.session_id.clone(),
                    RemoteSessionEntry {
                        device_id: dev_id.clone(),
                        folder_id: s.folder_id,
                        session_id: s.session_id,
                        state,
                        generation,
                        revision,
                        occurred_at,
                        title,
                    },
                );
            }

            // Drop unread entries for sessions removed by the server (closed or
            // absent from a complete=true snapshot).
            for removed_sid in prev_sessions.keys() {
                if !next_sessions.contains_key(removed_sid) {
                    self.unread.remove(&(dev_id.clone(), removed_sid.clone()));
                }
            }

            self.devices.insert(
                dev_id.clone(),
                RemoteDeviceEntry {
                    device_id: dev_id,
                    name: dev.name,
                    platform: dev.platform,
                    online: dev.online,
                    window_online: dev.window_online,
                    last_seen_at: dev.last_seen_at,
                    inventory_loaded: true,
                    sessions: next_sessions,
                },
            );
        }

        // Remove revoked devices no longer in the catalog/statuses response.
        self.devices.retain(|id, _| seen_devices.contains(id));
        self.unread.retain(|(d, _)| seen_devices.contains(d));
        notifications
    }

    /// Applies one incremental SSE frame from `GET /hosts/statuses/stream`.
    pub fn apply_stream_event(
        &mut self,
        own_device_id: Option<&str>,
        event: ServerStatusStreamEvent,
    ) -> Vec<StatusNotification> {
        let own = own_device_id.map(str::to_lowercase);
        let mut notifications = Vec::new();
        match event {
            ServerStatusStreamEvent::Device {
                device_id,
                online,
                window_online,
                occurred_at,
            } => {
                let dev_id = device_id.to_lowercase();
                if own.as_deref() == Some(dev_id.as_str()) {
                    return notifications;
                }
                let entry =
                    self.devices
                        .entry(dev_id.clone())
                        .or_insert_with(|| RemoteDeviceEntry {
                            device_id: dev_id.clone(),
                            name: String::new(),
                            platform: String::new(),
                            online,
                            window_online: window_online.unwrap_or(online),
                            last_seen_at: None,
                            inventory_loaded: false,
                            sessions: std::collections::HashMap::new(),
                        });
                entry.online = online;
                if let Some(win_on) = window_online {
                    entry.window_online = win_on;
                } else if !online {
                    entry.window_online = false;
                }
                if !occurred_at.is_empty() {
                    entry.last_seen_at = Some(occurred_at);
                }
                if !online {
                    // "Unknown != gone": keep all sessions visible as Unknown.
                    for session in entry.sessions.values_mut() {
                        session.state = RemoteSessionState::Unknown;
                    }
                } else if window_online == Some(false) {
                    // Host online (files still accessible), Window closed: project AppNotRunning.
                    for session in entry.sessions.values_mut() {
                        session.state = RemoteSessionState::AppNotRunning;
                    }
                }
            }
            ServerStatusStreamEvent::Status {
                device_id,
                folder_id,
                session_id,
                state,
                generation,
                revision,
                occurred_at,
            } => {
                let dev_id = device_id.to_lowercase();
                if own.as_deref() == Some(dev_id.as_str()) {
                    return notifications;
                }
                let dev_name = self
                    .devices
                    .get(&dev_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                let entry =
                    self.devices
                        .entry(dev_id.clone())
                        .or_insert_with(|| RemoteDeviceEntry {
                            device_id: dev_id.clone(),
                            name: dev_name.clone(),
                            platform: String::new(),
                            online: true,
                            window_online: true,
                            last_seen_at: None,
                            inventory_loaded: false,
                            sessions: std::collections::HashMap::new(),
                        });

                if let Some(existing) = entry.sessions.get(&session_id)
                    && (generation, revision) < (existing.generation, existing.revision)
                {
                    return notifications;
                }

                if state == RemoteSessionState::Closed {
                    entry.sessions.remove(&session_id);
                    self.unread.remove(&(dev_id, session_id));
                    return notifications;
                }

                let prev = entry.sessions.get(&session_id);
                let prev_state = prev.map(|p| p.state);
                let title = prev.and_then(|p| p.title.clone());
                entry.online = true;
                entry.window_online = true;
                entry.sessions.insert(
                    session_id.clone(),
                    RemoteSessionEntry {
                        device_id: dev_id.clone(),
                        folder_id: folder_id.clone(),
                        session_id: session_id.clone(),
                        state,
                        generation,
                        revision,
                        occurred_at,
                        title: title.clone(),
                    },
                );
                let name = self
                    .devices
                    .get(&dev_id)
                    .map(|d| d.name.clone())
                    .unwrap_or(dev_name);
                self.record_transition(
                    &dev_id,
                    &name,
                    &folder_id,
                    &session_id,
                    prev_state,
                    state,
                    title,
                    &mut notifications,
                );
            }
        }
        notifications
    }

    #[allow(clippy::too_many_arguments)]
    fn record_transition(
        &mut self,
        device_id: &str,
        device_name: &str,
        folder_id: &str,
        session_id: &str,
        prev_state: Option<RemoteSessionState>,
        next_state: RemoteSessionState,
        title: Option<String>,
        notifications: &mut Vec<StatusNotification>,
    ) {
        if prev_state == Some(next_state) {
            return;
        }
        let key = (device_id.to_owned(), session_id.to_owned());
        let is_active = self.active_session.as_ref() == Some(&key);
        if next_state.needs_attention() && !self.muted_devices.contains(device_id) {
            notifications.push(StatusNotification {
                device_id: device_id.to_owned(),
                device_name: device_name.to_owned(),
                folder_id: folder_id.to_owned(),
                session_id: session_id.to_owned(),
                state: next_state,
                title,
            });
        } else if next_state == RemoteSessionState::Finished
            && matches!(
                prev_state,
                Some(
                    RemoteSessionState::Running
                        | RemoteSessionState::NeedsApproval
                        | RemoteSessionState::NeedsAnswer
                )
            )
            && !is_active
        {
            // Structured chat finished normally: mark unread only, NO OS notification.
            self.unread.insert(key);
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/unit/po_workspace/hosts/status_client.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/status_client.rs"]
mod integration_tests;
