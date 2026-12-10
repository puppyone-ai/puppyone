//! Starting one Personal BYO turn on the user's cloud computer. The port
//! does not run the CLI's protocol itself: the host gives it a
//! [`ByoTurnStarter`]. The desktop's starter drives po-agent's protocol
//! adapters over the computer's `execd` socket (and the legacy HTTP runs).
use crate::agent::contract::remote_byo::RemoteByoUpdate;
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::workspace::cloud::agent_compute_api::{
    Client as PersonalAgentClient, PersonalAgentRunRequest,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// One turn to start: what to run, and the credentials and computer state
/// captured when it was submitted.
pub struct ByoTurn {
    pub broker_and_binding: Option<(Arc<Broker>, Binding)>,
    pub client: PersonalAgentClient,
    pub project_id: String,
    pub vm_known_running: bool,
    pub request: PersonalAgentRunRequest,
    /// The CLI's own session, to continue a conversation.
    pub provider_session_id: Option<String>,
}

/// Starts a turn and hands back its live updates.
pub type ByoTurnStarter = Arc<dyn Fn(ByoTurn) -> PersonalByoStreamHandle + Send + Sync>;

/// Live handle to an active Personal BYO Agent streaming turn.
pub struct PersonalByoStreamHandle {
    pub updates: async_channel::Receiver<RemoteByoUpdate>,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    cancel: Cancellation,
    used_legacy_http: Arc<AtomicBool>,
}

impl PersonalByoStreamHandle {
    /// A running turn: its updates, the Stop it hears, the cancellation of its
    /// requests, and whether it fell back to the legacy HTTP runs.
    pub fn new(
        updates: async_channel::Receiver<RemoteByoUpdate>,
        stop: tokio::sync::oneshot::Sender<()>,
        cancel: Cancellation,
        used_legacy_http: Arc<AtomicBool>,
    ) -> Self {
        Self {
            updates,
            stop_tx: Some(stop),
            cancel,
            used_legacy_http,
        }
    }

    /// Tests: a turn whose updates a script sends; `stop` hears the Stop.
    #[cfg(test)]
    pub(crate) fn scripted(
        updates: async_channel::Receiver<RemoteByoUpdate>,
        stop: tokio::sync::oneshot::Sender<()>,
    ) -> Self {
        Self::new(
            updates,
            stop,
            Cancellation::default(),
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// Signals cancellation for this turn.
    ///
    /// Returns `true` when the turn fell back to the legacy blocking HTTP
    /// `/personal-agent/runs` path (so the caller should also POST `/runs/{id}/stop`);
    /// returns `false` when native `execd` WebSocket streaming handled the stop directly.
    pub fn request_stop(&mut self) -> bool {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.cancel.cancel();
        self.used_legacy_http.load(Ordering::SeqCst)
    }
}
