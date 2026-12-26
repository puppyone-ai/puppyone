//! [`RemoteAgentSessionPort`]: another computer's Agent sessions over its
//! SSH channel (`puppyone-agent-session`), unified over [`AgentClient`].
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, MachineKind, RunEvent,
    RunSource, SessionCommand, SessionCommandOutcome, SessionControlAction, SessionPortError,
    SessionStatus, SessionSummary, SubmitTurn,
};
use crate::server_access::agent::channel::AgentClient;
use crate::server_access::agent_session::RemoteAgentSessionClient;
use std::sync::Arc;

/// Synchronous [`AgentSessionPort`] adapter over [`RemoteAgentSessionClient`],
/// backed by the unified Channel 1 [`AgentClient`].
#[derive(Clone)]
pub struct RemoteAgentSessionPort {
    inner: AgentClient,
}

impl RemoteAgentSessionPort {
    pub fn rename_session(
        &self,
        session_id: String,
        title: String,
    ) -> Result<String, SessionPortError> {
        self.inner.rename_session(session_id, title)
    }

    pub fn new(client: RemoteAgentSessionClient) -> Self {
        Self {
            inner: AgentClient::direct(client, MachineKind::RemoteComputer, None),
        }
    }
}

impl AgentSessionPort for RemoteAgentSessionPort {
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
impl RunSource for RemoteAgentSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.inner.get_runs(session_id)
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.inner.poll_events(run_id, after_seq)
    }
}
