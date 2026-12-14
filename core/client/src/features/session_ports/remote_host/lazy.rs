//! [`LazyRemoteAgentSessionPort`]: a chat on another computer that opens
//! before the computer answers, unified over [`HostClient::remote_ssh`].
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent, RunSource,
    SessionCommand, SessionCommandOutcome, SessionControlAction, SessionPortError, SessionStatus,
    SessionSummary, SubmitTurn,
};
use crate::features::session_ports::host::HostClient;
use crate::workspace::hosts::remote::Hosts;
use std::sync::Arc;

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
}

impl LazyRemoteAgentSessionPort {
    pub fn new(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self {
            inner: HostClient::remote_ssh(hosts, folder_id, device_name),
        }
    }
}

impl AgentSessionPort for LazyRemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.inner.capabilities()
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.inner.list_sessions(limit)
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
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
