//! [`CloudComputerSessionPort`]: a chat with one Agent CLI on the person's
//! cloud computer, through the computer's PuppyOne Host.
use super::reach::Reach;
use crate::agent::contract::provider_catalog::lookup_provider;
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, ProviderCapability, RunEvent,
    RunSessions, RunSource, SessionControlAction, SessionPortError, SessionStatus, SessionSummary,
    SubmitTurn,
};
use crate::features::session_ports::remote_host::LazyRemoteAgentSessionPort;
use crate::workspace::hosts::remote::Hosts;
use std::sync::{Arc, Mutex};

/// The Agent a chat on a cloud computer runs, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChoice {
    /// The product's id (`claude`, `codex`, `github-copilot`).
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// One Agent on the person's cloud computer. Showing the chat wakes
/// nothing: until its first turn (or its saved conversation is read) it
/// offers the chosen Agent from the catalog; then it reaches the computer
/// once and talks to its Host as another computer's chat.
pub struct CloudComputerSessionPort {
    hosts: Arc<Hosts>,
    reach: Reach,
    choice: Mutex<AgentChoice>,
    host: Mutex<Option<Arc<LazyRemoteAgentSessionPort>>>,
    /// What the Host said it offers, once asked off the UI thread.
    offered: Mutex<Option<MachineCapabilities>>,
    sessions: RunSessions,
}

impl CloudComputerSessionPort {
    pub fn new(hosts: Arc<Hosts>, reach: Reach, choice: AgentChoice) -> Self {
        Self {
            hosts,
            reach,
            choice: Mutex::new(choice),
            host: Mutex::default(),
            offered: Mutex::default(),
            sessions: RunSessions::new(None),
        }
    }

    /// The Agent this chat runs.
    pub fn agent(&self) -> String {
        self.choice.lock().unwrap().agent.clone()
    }

    /// The model and reasoning the next turns ask for.
    pub fn choose(&self, model: Option<String>, effort: Option<String>) {
        let mut choice = self.choice.lock().unwrap();
        choice.model = model;
        choice.effort = effort;
    }

    /// The computer's Host, reached on first use: this wakes the computer.
    fn host(&self) -> Result<Arc<LazyRemoteAgentSessionPort>, SessionPortError> {
        if let Some(host) = self.host.lock().unwrap().clone() {
            return Ok(host);
        }
        let found = (self.reach)()?;
        let host = Arc::new(LazyRemoteAgentSessionPort::new(
            self.hosts.clone(),
            found.folder_id,
            found.name,
        ));
        *self.host.lock().unwrap() = Some(host.clone());
        let offered = host.capabilities();
        if !offered.providers.is_empty() {
            *self.offered.lock().unwrap() = Some(offered);
        }
        Ok(host)
    }

    /// The chosen Agent as the catalog describes it.
    fn catalog_entry(&self) -> ProviderCapability {
        let agent = self.agent();
        match lookup_provider(&agent) {
            Some(spec) => ProviderCapability::from_catalog(
                spec.id.0.to_string(),
                spec.display_name.to_string(),
                Some(spec.icon_key.to_string()),
                Vec::new(),
                Vec::new(),
            ),
            None => ProviderCapability::from_catalog(agent.clone(), agent, None, vec![], vec![]),
        }
    }
}

impl AgentSessionPort for CloudComputerSessionPort {
    /// Only the chosen Agent: the chat runs that one.
    fn capabilities(&self) -> MachineCapabilities {
        let agent = self.agent();
        let mut capabilities = self
            .offered
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| MachineCapabilities::remote_host(Vec::new()));
        capabilities.providers.retain(|p| p.id == agent);
        if capabilities.providers.is_empty() {
            capabilities.providers.push(self.catalog_entry());
        }
        capabilities
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.host()?.list_sessions(limit)
    }

    fn submit(&self, mut turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let choice = self.choice.lock().unwrap().clone();
        turn.provider_id = Some(choice.agent);
        turn.model_id = turn.model_id.or(choice.model);
        turn.effort = turn.effort.or(choice.effort);
        let run = self.host()?.submit(turn)?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        if let SessionControlAction::SetControls { model, effort, .. } = &action {
            let mut choice = self.choice.lock().unwrap();
            if model.is_some() {
                choice.model = model.clone();
            }
            if effort.is_some() {
                choice.effort = effort.clone();
            }
        }
        let run = self.host()?.control(run_id, action)?;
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

/// The Host reports the session's turns as runs.
impl RunSource for CloudComputerSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.host()?.get_runs(session_id)
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.host()?.poll_events(run_id, after_seq)
    }
}
