//! Reconcile session status for other computers without opening a tunnel.
use crate::cloud_access::devices::status::{
    RemoteDeviceStatuses, RemoteSessionState, ServerStatusStreamEvent,
};

/// Per-session state on the requesting computer (Cloud statuses and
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

/// Status for one computer.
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

/// State for the active login:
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
    pub(super) fn bind_registration(&mut self, registration: &str, device: &str) -> bool {
        let source = registration.to_lowercase();
        let target = device.to_lowercase();
        if source == target || source.is_empty() || target.is_empty() {
            return false;
        }
        let mut changed = false;
        if let Some(mut entry) = self.devices.remove(&source) {
            entry.device_id.clone_from(&target);
            for session in entry.sessions.values_mut() {
                session.device_id.clone_from(&target);
            }
            self.devices.entry(target.clone()).or_insert(entry);
            changed = true;
        }
        if self.muted_devices.remove(&source) {
            self.muted_devices.insert(target.clone());
            changed = true;
        }
        if let Some((id, _)) = &mut self.active_session
            && *id == source
        {
            id.clone_from(&target);
            changed = true;
        }
        if changed {
            // The stable ID may already have a newer inventory. Do not attach
            // unread flags to sessions that did not survive reconciliation.
            self.unread = self
                .unread
                .drain()
                .filter_map(|(id, session)| {
                    if id != source {
                        return Some((id, session));
                    }
                    self.devices
                        .get(&target)
                        .is_some_and(|entry| entry.sessions.contains_key(&session))
                        .then(|| (target.clone(), session))
                })
                .collect();
        }
        changed
    }

    /// Late local identity discovery must also remove any early snapshot.
    pub(super) fn remove_device(&mut self, device: &str) -> bool {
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

    pub(super) fn clear(&mut self) {
        self.devices.clear();
        self.muted_devices.clear();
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
    pub(super) fn apply_reconcile(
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
                        // Offline Server (Unknown) or closed Window (AppNotRunning):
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

    /// A snapshot without the feed that brings it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reconcile_for_test(&mut self, devices: Vec<RemoteDeviceStatuses>) {
        self.apply_reconcile(None, devices);
    }

    /// Applies one incremental SSE frame from `GET /hosts/statuses/stream`.
    pub(super) fn apply_stream_event(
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
                    // Server online (files still accessible), Window closed: project AppNotRunning.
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
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/session_status/store.rs"]
mod unit_tests;
