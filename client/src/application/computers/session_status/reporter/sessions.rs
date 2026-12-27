//! Local sidebar projection. Session IDs and paths here are never sent to Cloud.
use super::super::LocalSessionObservation;
use crate::cloud_access::devices::status::RemoteSessionState;
use po_contracts::agent::contract::session_status::{ServerSessionState, SessionStatusObservation};
use std::{collections::BTreeMap, path::PathBuf};

/// A local Server session observed through the peer channel. The channel
/// identifies a source of updates, not the device that created the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalRemoteSessionInfo {
    pub session_id: String,
    pub workspace_root: PathBuf,
    pub state: RemoteSessionState,
    pub occurred_at: String,
}

#[derive(Default)]
pub(super) struct RemoteSessions(BTreeMap<String, LocalRemoteSessionInfo>);

impl RemoteSessions {
    pub fn reconcile(&mut self, sessions: &[SessionStatusObservation]) {
        self.0.clear();
        for obs in sessions {
            self.observe(obs);
        }
    }

    pub fn observe(&mut self, obs: &SessionStatusObservation) -> bool {
        if !obs.is_remote_channel() || obs.state == ServerSessionState::Closed {
            return self.0.remove(&obs.session_id).is_some();
        }
        let info = LocalRemoteSessionInfo {
            session_id: obs.session_id.clone(),
            workspace_root: PathBuf::from(&obs.workspace_root),
            state: to_remote_state(obs.state),
            occurred_at: obs.occurred_at.clone(),
        };
        if self.0.get(&obs.session_id) == Some(&info) {
            return false;
        }
        self.0.insert(obs.session_id.clone(), info);
        true
    }

    pub fn list(&self) -> Vec<LocalRemoteSessionInfo> {
        self.0.values().cloned().collect()
    }
}

fn to_remote_state(state: ServerSessionState) -> RemoteSessionState {
    match state {
        ServerSessionState::Running => RemoteSessionState::Running,
        ServerSessionState::NeedsApproval => RemoteSessionState::NeedsApproval,
        ServerSessionState::NeedsAnswer => RemoteSessionState::NeedsAnswer,
        ServerSessionState::Finished => RemoteSessionState::Finished,
        ServerSessionState::Failed => RemoteSessionState::Failed,
        ServerSessionState::Closed => RemoteSessionState::Closed,
    }
}

pub(super) fn to_local_observation(obs: &SessionStatusObservation) -> LocalSessionObservation {
    LocalSessionObservation {
        session_id: obs.session_id.clone(),
        workspace_root: PathBuf::from(&obs.workspace_root),
        state: to_remote_state(obs.state),
        revision: obs.revision,
        occurred_at: obs.occurred_at.clone(),
    }
}
