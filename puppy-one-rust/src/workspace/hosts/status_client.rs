//! Authenticated Cloud client for the cross-machine session status plane (P3/P4/P5).
//!
//! Talks strictly to `/hosts/devices/{device}/sessions/{status,snapshot}`,
//! `/hosts/statuses`, and `/hosts/statuses/stream` (SSE) through `cloud::auth::Broker`.
//! Never sends titles, filesystem paths, prompts, or conversation content.
use crate::cloud::auth::{
    Broker, Cancellation, Error as AuthError, StreamEvent,
    model::{ApiRequest, Binding},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// Coarse cross-machine session status (including `unknown` when a device is offline).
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
    pub revision: u64,
    pub occurred_at: String,
}

/// One remote session entry returned by `GET /hosts/statuses`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RemoteSessionStatus {
    pub folder_id: String,
    pub session_id: String,
    pub state: RemoteSessionState,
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
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub sessions: Vec<RemoteSessionStatus>,
}

/// Event decoded from `GET /hosts/statuses/stream` (SSE).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStatusStreamEvent {
    Status {
        device_id: String,
        folder_id: String,
        session_id: String,
        state: RemoteSessionState,
        revision: u64,
        occurred_at: String,
    },
    Device {
        device_id: String,
        online: bool,
        occurred_at: String,
    },
}

/// Reports a single opaque status transition for one of this user's active devices.
pub fn report_session_status(
    broker: &Arc<Broker>,
    binding: &Binding,
    device_id: &str,
    payload: &SessionStatusPayload,
    cancel: &Cancellation,
) -> Result<Value, AuthError> {
    let body = serde_json::to_value(payload).map_err(|_| AuthError::InvalidResponse)?;
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::POST,
        path: format!("/hosts/devices/{device_id}/sessions/status"),
        query: vec![],
        body: Some(body),
    };
    broker.request_scoped(binding, &request, cancel)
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
    broker.request_scoped(binding, &request, cancel)
}

/// Reads all non-revoked devices and their session statuses (`unknown` when offline).
pub fn fetch_statuses(
    broker: &Arc<Broker>,
    binding: &Binding,
    cancel: &Cancellation,
) -> Result<Vec<RemoteDeviceStatuses>, AuthError> {
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::GET,
        path: "/hosts/statuses".into(),
        query: vec![],
        body: None,
    };
    let value = broker.request_scoped(binding, &request, cancel)?;
    parse_statuses_response(&value).ok_or(AuthError::InvalidResponse)
}

pub fn parse_statuses_response(value: &Value) -> Option<Vec<RemoteDeviceStatuses>> {
    let devices = value.get("devices")?.as_array()?;
    let mut out = Vec::with_capacity(devices.len());
    for item in devices {
        if let Ok(mut dev) = serde_json::from_value::<RemoteDeviceStatuses>(item.clone()) {
            dev.id = dev.id.to_lowercase();
            for session in &mut dev.sessions {
                session.folder_id = session.folder_id.to_lowercase();
            }
            out.push(dev);
        }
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
    pub fn push(&mut self, chunk: &[u8]) -> Vec<HostStatusStreamEvent> {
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

    fn flush_event(&mut self) -> Option<HostStatusStreamEvent> {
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
                    revision: u64,
                    #[serde(default)]
                    occurred_at: String,
                }
                let raw: RawStatus = serde_json::from_value(value).ok()?;
                Some(HostStatusStreamEvent::Status {
                    device_id: raw.device_id.to_lowercase(),
                    folder_id: raw.folder_id.to_lowercase(),
                    session_id: raw.session_id,
                    state: raw.state,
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
                    occurred_at: String,
                }
                let raw: RawDevice = serde_json::from_value(value).ok()?;
                Some(HostStatusStreamEvent::Device {
                    device_id: raw.device_id.to_lowercase(),
                    online: raw.online,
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
    mut on_connected: impl FnMut() + Send,
    mut on_event: impl FnMut(HostStatusStreamEvent) -> bool + Send,
) -> Result<(), AuthError> {
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::GET,
        path: "/hosts/statuses/stream".into(),
        query: vec![],
        body: None,
    };
    let mut parser = SseStatusParser::default();
    broker.stream(binding, &request, cancel, &mut |event| match event {
        StreamEvent::Connected => {
            on_connected();
            Ok(())
        }
        StreamEvent::Data(bytes) => {
            for parsed in parser.push(bytes) {
                if !on_event(parsed) {
                    return Err(AuthError::Cancelled);
                }
            }
            Ok(())
        }
        StreamEvent::Reservation(_) => Ok(()),
    })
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
/// - Filters strictly to active shared-with-agent folders (never `$HOME` or unshared);
/// - Deduplicates repeated streaming commits while coarse state is unchanged;
/// - Keeps reported revisions strictly monotonic;
/// - Tracks reconnect/failure recovery so a full `complete: true` snapshot reconciles state.
pub struct StatusReporterCore {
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
        Self {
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
                revision: obs.revision.max(prev_rev.saturating_add(1)),
                occurred_at: obs.occurred_at.clone(),
            };
            if transport.send_status(&device_id, &payload).is_err() {
                self.needs_snapshot = true;
                return false;
            }
            return true;
        }

        if obs.state == RemoteSessionState::Unknown {
            return false;
        }

        let Some((device_id, folder_id)) = resolve_folder(&obs.workspace_root) else {
            // Session is outside shared-with-agent folders (or in `$HOME`).
            // If it was previously reported before the folder was unshared, clear it.
            if let Some((prev_device, prev_folder, _, prev_rev)) =
                self.last_sent.remove(&obs.session_id)
            {
                let payload = SessionStatusPayload {
                    folder_id: prev_folder,
                    session_id: obs.session_id.clone(),
                    state: RemoteSessionState::Closed,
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
    /// live sessions located inside shared-with-agent folders (never `$HOME`).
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
                    RemoteSessionState::Closed | RemoteSessionState::Unknown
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
    pub revision: u64,
    pub occurred_at: String,
    /// Lazily fetched over Channel 1 when expanding a remote computer; NEVER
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
    pub last_seen_at: Option<String>,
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
                let (state, revision, occurred_at) = match prev {
                    Some(existing) if s.state == RemoteSessionState::Unknown => {
                        // Offline device: show Unknown while keeping the highest revision.
                        (
                            RemoteSessionState::Unknown,
                            existing.revision.max(s.revision),
                            if s.occurred_at.is_empty() {
                                existing.occurred_at.clone()
                            } else {
                                s.occurred_at
                            },
                        )
                    }
                    Some(existing) if s.revision < existing.revision => (
                        existing.state,
                        existing.revision,
                        existing.occurred_at.clone(),
                    ),
                    _ => (s.state, s.revision, s.occurred_at),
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
                    last_seen_at: dev.last_seen_at,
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
        event: HostStatusStreamEvent,
    ) -> Vec<StatusNotification> {
        let own = own_device_id.map(str::to_lowercase);
        let mut notifications = Vec::new();
        match event {
            HostStatusStreamEvent::Device {
                device_id,
                online,
                occurred_at,
            } => {
                let dev_id = device_id.to_lowercase();
                if own.as_deref() == Some(dev_id.as_str()) {
                    return notifications;
                }
                let entry = self
                    .devices
                    .entry(dev_id.clone())
                    .or_insert_with(|| RemoteDeviceEntry {
                        device_id: dev_id.clone(),
                        name: String::new(),
                        platform: String::new(),
                        online,
                        last_seen_at: None,
                        sessions: std::collections::HashMap::new(),
                    });
                entry.online = online;
                if !occurred_at.is_empty() {
                    entry.last_seen_at = Some(occurred_at);
                }
                if !online {
                    // "Unknown != gone": keep all sessions visible as Unknown.
                    for session in entry.sessions.values_mut() {
                        session.state = RemoteSessionState::Unknown;
                    }
                }
            }
            HostStatusStreamEvent::Status {
                device_id,
                folder_id,
                session_id,
                state,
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
                let entry = self
                    .devices
                    .entry(dev_id.clone())
                    .or_insert_with(|| RemoteDeviceEntry {
                        device_id: dev_id.clone(),
                        name: dev_name.clone(),
                        platform: String::new(),
                        online: true,
                        last_seen_at: None,
                        sessions: std::collections::HashMap::new(),
                    });

                if let Some(existing) = entry.sessions.get(&session_id)
                    && revision < existing.revision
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
                entry.sessions.insert(
                    session_id.clone(),
                    RemoteSessionEntry {
                        device_id: dev_id.clone(),
                        folder_id: folder_id.clone(),
                        session_id: session_id.clone(),
                        state,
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
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    #[test]
    fn status_payload_serializes_only_opaque_ids_and_state() {
        let payload = SessionStatusPayload {
            folder_id: "cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(),
            session_id: "11111111-1111-4111-8111-111111111111".into(),
            state: RemoteSessionState::NeedsApproval,
            revision: 7,
            occurred_at: "2026-12-08T01:00:00Z".into(),
        };
        let obj = serde_json::to_value(&payload).unwrap();
        let keys: Vec<&str> = obj
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            vec!["folder_id", "session_id", "state", "revision", "occurred_at"]
        );
        assert_eq!(obj["state"], "needs_approval");
    }

    #[test]
    fn sse_parser_handles_chunked_status_device_and_keepalive_frames() {
        let mut parser = SseStatusParser::default();
        assert!(parser.push(b": connected\n\n").is_empty());
        assert!(parser.push(b"event: status\ndata: {\"device_id\":\"AA\",").is_empty());
        let batch = parser.push(
            b"\"folder_id\":\"BB\",\"session_id\":\"s1\",\"state\":\"needs_answer\",\"revision\":9,\"occurred_at\":\"2026-12-08T01:00:00Z\"}\n\n: keepalive\n\nevent: device\ndata: {\"device_id\":\"AA\",\"online\":false,\"occurred_at\":\"2026-12-08T01:01:00Z\"}\n\n",
        );
        assert_eq!(
            batch,
            vec![
                HostStatusStreamEvent::Status {
                    device_id: "aa".into(),
                    folder_id: "bb".into(),
                    session_id: "s1".into(),
                    state: RemoteSessionState::NeedsAnswer,
                    revision: 9,
                    occurred_at: "2026-12-08T01:00:00Z".into(),
                },
                HostStatusStreamEvent::Device {
                    device_id: "aa".into(),
                    online: false,
                    occurred_at: "2026-12-08T01:01:00Z".into(),
                },
            ]
        );
    }

    #[derive(Default)]
    struct MockTransport {
        statuses: Mutex<Vec<(String, SessionStatusPayload)>>,
        snapshots: Mutex<Vec<(String, bool, Vec<SessionStatusPayload>)>>,
        fail_next: Mutex<bool>,
    }

    impl StatusTransport for MockTransport {
        fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String> {
            let mut fail = self.fail_next.lock().unwrap();
            if *fail {
                *fail = false;
                return Err("offline".into());
            }
            self.statuses
                .lock()
                .unwrap()
                .push((device_id.to_owned(), payload.clone()));
            Ok(())
        }

        fn send_snapshot(
            &self,
            device_id: &str,
            complete: bool,
            sessions: &[SessionStatusPayload],
        ) -> Result<(), String> {
            self.snapshots
                .lock()
                .unwrap()
                .push((device_id.to_owned(), complete, sessions.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn reporter_filters_unshared_and_home_dedups_streaming_and_recovers_with_snapshot() {
        let shared = PathBuf::from("/work/shared");
        let unshared = PathBuf::from("/work/private");
        let home = crate::platform::paths::home_dir();
        let resolve = |root: &Path| {
            if super::super::agent_session::is_home_directory(root) {
                return None;
            }
            (root == shared).then(|| ("dev-1".into(), "folder-1".into()))
        };

        let transport = MockTransport::default();
        let mut core = StatusReporterCore::new();

        // 1. Unshared & $HOME sessions are never reported.
        assert!(!core.handle_observation(
            &LocalSessionObservation {
                session_id: "s-priv".into(),
                workspace_root: unshared.clone(),
                state: RemoteSessionState::Running,
                revision: 1,
                occurred_at: "2026-12-08T01:00:00Z".into(),
            },
            &resolve,
            &transport,
        ));
        if !home.as_os_str().is_empty() {
            assert!(!core.handle_observation(
                &LocalSessionObservation {
                    session_id: "s-home".into(),
                    workspace_root: home.clone(),
                    state: RemoteSessionState::Running,
                    revision: 1,
                    occurred_at: "2026-12-08T01:00:00Z".into(),
                },
                &resolve,
                &transport,
            ));
        }
        assert!(transport.statuses.lock().unwrap().is_empty());

        // 2. Shared session transitions: Running -> Running (deduped!) -> NeedsApproval -> Finished -> Closed.
        assert!(core.handle_observation(
            &LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::Running,
                revision: 2,
                occurred_at: "2026-12-08T01:00:00Z".into(),
            },
            &resolve,
            &transport,
        ));
        // Token-delta commit keeping Running state is NOT spammed over HTTP.
        assert!(!core.handle_observation(
            &LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::Running,
                revision: 3,
                occurred_at: "2026-12-08T01:00:01Z".into(),
            },
            &resolve,
            &transport,
        ));
        assert!(core.handle_observation(
            &LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::NeedsApproval,
                revision: 7,
                occurred_at: "2026-12-08T01:00:02Z".into(),
            },
            &resolve,
            &transport,
        ));
        // Simulate transient offline failure -> sets needs_snapshot.
        *transport.fail_next.lock().unwrap() = true;
        assert!(!core.handle_observation(
            &LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::Finished,
                revision: 9,
                occurred_at: "2026-12-08T01:00:03Z".into(),
            },
            &resolve,
            &transport,
        ));
        assert!(core.needs_snapshot());

        // Reconnect triggers full complete=true snapshot containing ONLY shared sessions.
        assert!(core.send_full_snapshot(
            "dev-1",
            &[
                LocalSessionObservation {
                    session_id: "s1".into(),
                    workspace_root: shared.clone(),
                    state: RemoteSessionState::Finished,
                    revision: 9,
                    occurred_at: "2026-12-08T01:00:03Z".into(),
                },
                LocalSessionObservation {
                    session_id: "s-priv".into(),
                    workspace_root: unshared,
                    state: RemoteSessionState::Running,
                    revision: 4,
                    occurred_at: "2026-12-08T01:00:03Z".into(),
                },
            ],
            &resolve,
            &transport,
        ));
        assert!(!core.needs_snapshot());
        let snaps = transport.snapshots.lock().unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].1, true);
        assert_eq!(snaps[0].2.len(), 1);
        assert_eq!(snaps[0].2[0].session_id, "s1");
        assert_eq!(snaps[0].2[0].state, RemoteSessionState::Finished);
        assert_eq!(snaps[0].2[0].revision, 9);

        // Closing s1 sends Closed with strictly greater revision (10).
        assert!(core.handle_observation(
            &LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::Closed,
                revision: 10,
                occurred_at: "2026-12-08T01:00:04Z".into(),
            },
            &resolve,
            &transport,
        ));
        let sent = transport.statuses.lock().unwrap();
        assert_eq!(sent.last().unwrap().1.state, RemoteSessionState::Closed);
        assert_eq!(sent.last().unwrap().1.revision, 10);
    }

    #[test]
    fn remote_status_store_reconciles_by_revision_keeps_offline_unknown_and_respects_mute() {
        let mut store = RemoteStatusStore::new();
        // 1. Initial reconcile ignores own device and adds remote device A.
        let notes = store.apply_reconcile(
            Some("dev-self"),
            vec![
                RemoteDeviceStatuses {
                    id: "dev-self".into(),
                    name: "This Mac".into(),
                    platform: "darwin".into(),
                    state: "active".into(),
                    online: true,
                    last_seen_at: None,
                    sessions: vec![RemoteSessionStatus {
                        folder_id: "f0".into(),
                        session_id: "own-s".into(),
                        state: RemoteSessionState::NeedsApproval,
                        revision: 1,
                        occurred_at: "2026-12-08T01:00:00Z".into(),
                        updated_at: String::new(),
                    }],
                },
                RemoteDeviceStatuses {
                    id: "dev-a".into(),
                    name: "Mac Studio".into(),
                    platform: "darwin".into(),
                    state: "active".into(),
                    online: true,
                    last_seen_at: None,
                    sessions: vec![RemoteSessionStatus {
                        folder_id: "f-a".into(),
                        session_id: "s1".into(),
                        state: RemoteSessionState::Running,
                        revision: 5,
                        occurred_at: "2026-12-08T01:00:00Z".into(),
                        updated_at: String::new(),
                    }],
                },
            ],
        );
        assert!(notes.is_empty());
        assert!(store.device("dev-self").is_none());
        assert_eq!(
            store.session("dev-a", "s1").unwrap().state,
            RemoteSessionState::Running
        );

        // Merge Channel 1 title without touching state/revision.
        assert!(store.merge_titles("dev-a", &[("s1".into(), "Fix auth bug".into())]));
        assert_eq!(
            store.session("dev-a", "s1").unwrap().title.as_deref(),
            Some("Fix auth bug")
        );

        // 2. Stale SSE frame (revision 4 < 5) is ignored.
        let stale = store.apply_stream_event(
            Some("dev-self"),
            HostStatusStreamEvent::Status {
                device_id: "dev-a".into(),
                folder_id: "f-a".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::Finished,
                revision: 4,
                occurred_at: "2026-12-08T00:59:00Z".into(),
            },
        );
        assert!(stale.is_empty());
        assert_eq!(
            store.session("dev-a", "s1").unwrap().state,
            RemoteSessionState::Running
        );

        // 3. NeedsApproval emits OS notification (with title preserved).
        let apr = store.apply_stream_event(
            Some("dev-self"),
            HostStatusStreamEvent::Status {
                device_id: "dev-a".into(),
                folder_id: "f-a".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::NeedsApproval,
                revision: 6,
                occurred_at: "2026-12-08T01:01:00Z".into(),
            },
        );
        assert_eq!(apr.len(), 1);
        assert_eq!(apr[0].state, RemoteSessionState::NeedsApproval);
        assert_eq!(apr[0].title.as_deref(), Some("Fix auth bug"));

        // 4. Finished marks unread ONLY (no OS notification).
        let done = store.apply_stream_event(
            Some("dev-self"),
            HostStatusStreamEvent::Status {
                device_id: "dev-a".into(),
                folder_id: "f-a".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::Finished,
                revision: 7,
                occurred_at: "2026-12-08T01:02:00Z".into(),
            },
        );
        assert!(done.is_empty());
        assert!(store.is_unread("dev-a", "s1"));

        // 5. Device offline flips session to Unknown WITHOUT deleting it.
        let offline = store.apply_stream_event(
            Some("dev-self"),
            HostStatusStreamEvent::Device {
                device_id: "dev-a".into(),
                online: false,
                occurred_at: "2026-12-08T01:03:00Z".into(),
            },
        );
        assert!(offline.is_empty());
        assert!(!store.device("dev-a").unwrap().online);
        assert_eq!(
            store.session("dev-a", "s1").unwrap().state,
            RemoteSessionState::Unknown
        );
        assert_eq!(store.session("dev-a", "s1").unwrap().revision, 7);

        // 6. Muting dev-a suppresses NeedsAnswer notifications on reconnect.
        assert!(store.toggle_device_muted("dev-a"));
        let recon = store.apply_reconcile(
            Some("dev-self"),
            vec![RemoteDeviceStatuses {
                id: "dev-a".into(),
                name: "Mac Studio".into(),
                platform: "darwin".into(),
                state: "active".into(),
                online: true,
                last_seen_at: None,
                sessions: vec![RemoteSessionStatus {
                    folder_id: "f-a".into(),
                    session_id: "s1".into(),
                    state: RemoteSessionState::NeedsAnswer,
                    revision: 8,
                    occurred_at: "2026-12-08T01:05:00Z".into(),
                    updated_at: String::new(),
                }],
            }],
        );
        assert!(recon.is_empty(), "muted device must not fire OS notifications");
        assert_eq!(
            store.session("dev-a", "s1").unwrap().state,
            RemoteSessionState::NeedsAnswer
        );

        // 7. Closed removes the session and clears unread.
        store.apply_stream_event(
            Some("dev-self"),
            HostStatusStreamEvent::Status {
                device_id: "dev-a".into(),
                folder_id: "f-a".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::Closed,
                revision: 9,
                occurred_at: "2026-12-08T01:06:00Z".into(),
            },
        );
        assert!(store.session("dev-a", "s1").is_none());
        assert!(!store.is_unread("dev-a", "s1"));
    }
}
