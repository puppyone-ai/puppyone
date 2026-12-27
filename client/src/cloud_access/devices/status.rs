//! Authenticated Cloud client for the cross-machine session status.
//!
//! Talks strictly to `/hosts/devices/{device}/sessions/{status,snapshot}`,
//! `/hosts/statuses`, and `/hosts/statuses/stream` (SSE) through the account broker.
//! Never sends titles, filesystem paths, prompts, or conversation content.
use po_transport::identity::{CLIENT_PREFIX, DeviceIdentity, Keychain};
use po_transport::profile::state_dir;
use crate::cloud_access::account::{
    Broker, Cancellation, Error as AuthError, StreamEvent,
    model::{ApiRequest, Binding},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// Coarse cross-machine session status (including `unknown` when Server is offline
/// and `app_not_running` when Server is online but the desktop Window is closed).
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

fn identity_for_binding(_broker: &Broker, binding: &Binding) -> DeviceIdentity {
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    if let Some(identity) = _broker.fixture_identity(false, binding.environment.api()) {
        return identity;
    }
    let dir = state_dir(&crate::platform::paths::server_data_dir());
    DeviceIdentity::personal(&dir, Box::new(Keychain), binding.environment.api())
}

pub(crate) fn client_identity(broker: &Broker, binding: &Binding) -> DeviceIdentity {
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    if let Some(identity) = broker.fixture_identity(true, binding.environment.api()) {
        return identity;
    }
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

/// A caller never registers a Server. Only Server operations use its existing credential.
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
        let identity = identity_for_binding(broker, binding);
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
pub(crate) fn note_signed_refusal(
    broker: &Broker,
    binding: &Binding,
    headers: &[(String, String)],
    error: &AuthError,
) {
    if removal_code(error) == Some("device_revoked")
        && let Some((_, device)) = headers
            .iter()
            .find(|(key, _)| key == po_transport::identity::CALLER_DEVICE_HEADER)
    {
        let (identity, id) = match device.strip_prefix(CLIENT_PREFIX) {
            Some(id) => (client_identity(broker, binding), id),
            None => (identity_for_binding(broker, binding), device.as_str()),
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

pub use po_transport::profile::next_status_generation;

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

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/devices/status.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/cloud_access/devices/status.rs"]
mod integration_tests;
