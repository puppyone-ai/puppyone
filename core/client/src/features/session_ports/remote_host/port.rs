//! [`RemoteAgentSessionPort`]: another computer's Agent sessions over its
//! SSH channel (`puppyone-agent-session`), the wire client
//! [`RemoteAgentSessionClient`] driven synchronously. The other computer
//! reports runs; their display is built here ([`RunSessions`]).
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent, RunSessions,
    RunSource, SessionControlAction, SessionPortError, SessionStatus, SessionSummary, SubmitTurn,
};
use crate::workspace::hosts::agent_session::RemoteAgentSessionClient;
use crate::workspace::hosts::remote::runtime;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct SelectedControls {
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
}

/// Synchronous [`AgentSessionPort`] adapter over [`RemoteAgentSessionClient`],
/// letting shared chat controllers talk to Machine B (`RemoteHost`) through
/// the exact same trait as Local and Cloud.
#[derive(Clone)]
pub struct RemoteAgentSessionPort {
    client: RemoteAgentSessionClient,
    cached_capabilities: Arc<Mutex<Option<MachineCapabilities>>>,
    selected_controls: Arc<Mutex<SelectedControls>>,
    sessions: Arc<RunSessions>,
}

impl RemoteAgentSessionPort {
    pub fn new(client: RemoteAgentSessionClient) -> Self {
        Self {
            client,
            cached_capabilities: Arc::default(),
            selected_controls: Arc::default(),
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

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        {
            let mut selected = self.selected_controls.lock().unwrap();
            if turn.provider_id.is_some() {
                selected.provider_id = turn.provider_id.clone();
            }
            if turn.model_id.is_some() {
                selected.model = turn.model_id.clone();
            }
            if turn.effort.is_some() {
                selected.effort = turn.effort.clone();
            }
            if turn.mode_id.is_some() {
                selected.mode = turn.mode_id.clone();
            }
        }
        let run = self.run_async(self.client.submit(turn))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        if let SessionControlAction::SetControls {
            model,
            effort,
            mode,
        } = &action
        {
            let mut selected = self.selected_controls.lock().unwrap();
            if model.is_some() {
                selected.model = model.clone();
            }
            if effort.is_some() {
                selected.effort = effort.clone();
            }
            if mode.is_some() {
                selected.mode = mode.clone();
            }
        }
        let run = self.run_async(self.client.control(run_id.to_owned(), action))?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let mut status = self.sessions.status(session_id);
        if status.controls.is_empty()
            && let Some(caps) = self.cached_capabilities.lock().unwrap().clone()
        {
            let selected = self.selected_controls.lock().unwrap().clone();
            let provider = selected
                .provider_id
                .as_deref()
                .and_then(|pid| caps.providers.iter().find(|p| p.id == pid))
                .or_else(|| caps.providers.first());
            if let Some(provider) = provider {
                status.controls = provider.session_controls(
                    selected.model.as_deref(),
                    selected.effort.as_deref(),
                    selected.mode.as_deref(),
                );
            }
        }
        status
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session_id, after_revision)
    }
}

/// The other computer reports its sessions' turns as runs.
impl RunSource for RemoteAgentSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.run_async(self.client.get_runs(session_id.to_owned()))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.run_async(self.client.poll_events(run_id.to_owned(), after_seq))
    }
}
