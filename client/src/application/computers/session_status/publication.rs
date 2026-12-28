//! Publish only authorized, coarse session transitions, reconciling after a gap.
use crate::cloud_access::devices::status::{
    is_safe_opaque_session_id, RemoteSessionState, SessionStatusPayload,
};

/// Provider-neutral local session status observation fed into [`PublicationState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSessionObservation {
    pub session_id: String,
    pub workspace_root: std::path::PathBuf,
    pub state: RemoteSessionState,
    pub revision: u64,
    pub occurred_at: String,
}

/// Transport seam for [`PublicationState`] (production uses `Broker`, tests use a fake).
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
pub struct PublicationState {
    generation: u64,
    last_sent: std::collections::HashMap<String, (String, String, RemoteSessionState, u64)>,
    needs_snapshot: bool,
}

impl Default for PublicationState {
    fn default() -> Self {
        Self::new()
    }
}

impl PublicationState {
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

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/session_status/publication.rs"]
mod unit_tests;
