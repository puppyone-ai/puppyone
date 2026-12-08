//! [`RemoteAgentSessionPort`]: another computer's Agent sessions over its
//! SSH channel (`puppyone-agent-session`), the wire client
//! [`RemoteAgentSessionClient`] driven synchronously. The other computer
//! reports runs; their display is built here ([`RunSessions`]).
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent, RunSessions,
    SessionControlAction, SessionPortError, SessionStatus, SessionSummary, SubmitTurn,
};
use crate::workspace::hosts::agent_session::RemoteAgentSessionClient;
use crate::workspace::hosts::remote::runtime;
use std::sync::{Arc, Mutex};

/// Synchronous [`AgentSessionPort`] adapter over [`RemoteAgentSessionClient`],
/// letting shared chat controllers talk to Machine B (`RemoteHost`) through
/// the exact same trait as Local and Cloud.
#[derive(Clone)]
pub struct RemoteAgentSessionPort {
    client: RemoteAgentSessionClient,
    cached_capabilities: Arc<Mutex<Option<MachineCapabilities>>>,
    sessions: Arc<RunSessions>,
}

impl RemoteAgentSessionPort {
    pub fn new(client: RemoteAgentSessionClient) -> Self {
        Self {
            client,
            cached_capabilities: Arc::default(),
            sessions: Arc::new(RunSessions::new(None)),
        }
    }

    fn run_async<F, T>(&self, future: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
            Err(_) => runtime().block_on(future),
        }
    }
}

impl AgentSessionPort for RemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        if let Some(cached) = self.cached_capabilities.lock().unwrap().clone() {
            return cached;
        }
        match self.run_async(self.client.capabilities()) {
            Ok(caps) => {
                *self.cached_capabilities.lock().unwrap() = Some(caps.clone());
                caps
            }
            Err(_) => MachineCapabilities::remote_host(Vec::new()),
        }
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.run_async(self.client.list_sessions(limit))
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.run_async(self.client.get_runs(session_id.to_owned()))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let run = self.run_async(self.client.submit(turn))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        self.run_async(self.client.receipt(request_id.to_owned()))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.run_async(self.client.poll_events(run_id.to_owned(), after_seq))
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        let run = self.run_async(self.client.control(run_id.to_owned(), action))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        self.sessions.status(session_id)
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session_id, after_revision)
    }
}
