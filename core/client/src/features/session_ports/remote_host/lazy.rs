//! [`LazyRemoteAgentSessionPort`]: a chat on another computer that opens
//! before the computer answers, unified over [`HostClient::remote_ssh`].
use crate::agent::contract::session_port::{
    AgentCatalogMode, AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent,
    RunSource, SessionCommand, SessionCommandOutcome, SessionControlAction, SessionPortError,
    SessionStatus, SessionSummary, SubmitTurn,
};
use crate::features::session_ports::host::HostClient;
use crate::workspace::hosts::remote::{Hosts, runtime};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Zero-blocking lazy [`AgentSessionPort`] wrapper over [`HostClient::remote_ssh`].
///
/// Instantiated synchronously on the UI thread (`0ms`) when opening a remote
/// computer's session in ADE View; lazily opens Channel 1 over SSH on the
/// controller's background worker thread, reconnects cleanly after transient
/// drops, and formats `app_not_running` into a localized message naming the
/// remote computer without touching Channel 2 file access.
#[derive(Clone)]
pub struct LazyRemoteAgentSessionPort {
    inner: HostClient,
    // Shared by all views of this chat. A slow or offline peer must never
    // cause a second discovery for every render or retained-tab snapshot.
    discovery: Arc<Mutex<Discovery>>,
}

#[derive(Default)]
struct Discovery {
    pending: bool,
    retry_at: Option<Instant>,
}

impl LazyRemoteAgentSessionPort {
    /// Verify identity on a worker before enabling the first follow-up.
    pub fn restore_saved_session(
        &self,
        session: String,
        expected: Option<String>,
    ) -> Result<(), SessionPortError> {
        self.inner.restore_saved_session(session, expected)
    }

    pub fn new(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self {
            inner: HostClient::remote_ssh(hosts, folder_id, device_name),
            discovery: Arc::default(),
        }
    }
}

impl AgentSessionPort for LazyRemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        let mut state = self.discovery.lock().unwrap();
        if let Some(caps) = self.inner.cached_capabilities() {
            return caps;
        }
        if self.inner.restoring() {
            return MachineCapabilities::remote_host(Vec::new());
        }
        if !state.pending && state.retry_at.is_none_or(|deadline| Instant::now() >= deadline) {
            state.pending = true;
            let port = self.clone();
            runtime().spawn_blocking(move || {
                // discover publishes the result and wakes subscribed views.
                let result = port.inner.discover(false);
                let mut state = port.discovery.lock().unwrap();
                state.pending = false;
                state.retry_at = result.err().map(|_| Instant::now() + Duration::from_secs(10));
            });
        }
        MachineCapabilities::remote_host(Vec::new())
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.inner.list_sessions(limit)
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        // A sleeping cloud computer serves its history without a live Host.
        // Verify the binding on this worker when it first wakes for a turn.
        if let Some(sid) = turn.session_id.as_deref() {
            if self.inner.bound_session_id().is_none() {
                self.inner
                    .open_saved_session(sid, turn.provider_id.as_deref())?;
            }
        } else if self.inner.bound_session_id().is_none() {
            if let Some(agent) = &turn.provider_id {
                self.inner.select_provider(agent);
            } else {
                // A phone can send from a blank draft before discovery has
                // answered. Only a single choice is unambiguous here.
                let catalog = self.inner.agent_catalog(AgentCatalogMode::Summary, false)?;
                let [agent] = catalog.capabilities.providers.as_slice() else {
                    return Err(SessionPortError::invalid_input(
                        "Choose an Agent before starting a chat.",
                    ));
                };
                self.inner.select_provider(&agent.id);
            }
        }
        self.inner.submit(turn)
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        self.inner.control(run_id, action)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        self.inner.status(session_id)
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.inner.read_display(session_id, after_revision)
    }

    fn subscribe_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn FnOnce() + Send>> {
        self.inner.subscribe_wake(wake)
    }

    fn command(&self, command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        self.inner.command(command)
    }

    fn retry(&self) -> Result<(), SessionPortError> {
        self.inner.retry()
    }

    fn close_session(&self) {
        self.inner.close_session();
    }
}

/// The other computer reports its sessions' turns as runs.
impl RunSource for LazyRemoteAgentSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.inner.get_runs(session_id)
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.inner.poll_events(run_id, after_seq)
    }
}
