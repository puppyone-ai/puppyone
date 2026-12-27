//! [`CloudComputerSessionPort`]: a chat with one Agent CLI on the person's
//! cloud computer, through the computer's PuppyOne Server.
use super::catalog::{agent_icon_key, agent_label, is_built_in_agent};
use super::history::{CloudHistoryFold, map_history_error, session_record_to_summary};
use super::reach::Reach;
use crate::agent::contract::provider_catalog::lookup_provider;
use crate::agent::contract::session_port::{
    AgentSessionPort, CollaborationCapabilities, DisplayRead, DurableRun, MachineCapabilities,
    MachineKind, ProviderCapability, RunEvent, RunSessions, RunSource, SessionControlAction,
    SessionPortError, SessionStatus, SessionSummary, SubmitTurn,
};
use crate::agent::contract::session_port::{DurableRunState, SessionPortErrorCode};
use crate::server_access::agent::remote::LazyRemoteAgentSessionPort;
use crate::localization::tf;
use crate::cloud_access::computers::Client as CloudClient;
use crate::server_access::connections::ServerConnections;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct CloudHistorySource {
    client: CloudClient,
    project_id: String,
    device_id: Mutex<Option<String>>,
    folds: Mutex<HashMap<String, CloudHistoryFold>>,
}

impl CloudHistorySource {
    fn resolve_device_id(&self) -> Result<Option<String>, SessionPortError> {
        if let Some(dev) = self.device_id.lock().unwrap().clone() {
            return Ok(Some(dev));
        }
        let status = self
            .client
            .status(&self.project_id)
            .map_err(map_history_error)?;
        let dev = status.and_then(|wb| wb.server_device_id);
        if let Some(ref id) = dev {
            *self.device_id.lock().unwrap() = Some(id.clone());
        }
        Ok(dev)
    }
}

/// Told which Agent the computer's Server said is not signed in there.
pub type SignedOut = Arc<dyn Fn(&str) + Send + Sync>;

/// The Agent a chat on a cloud computer runs, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChoice {
    /// The product's id (`claude`, `codex`, `github-copilot`).
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// How a run the Server refused for an Agent not signed in there says so
/// (its [`SessionPortErrorCode`]).
const UNAUTHORIZED: &str = "Unauthorized";

/// One Agent on the person's cloud computer. Showing the chat wakes
/// nothing: until its first turn (or its saved conversation is read) it
/// offers the chosen Agent from the catalog; then it reaches the computer
/// once and talks to its Server as another computer's chat.
pub struct CloudComputerSessionPort {
    servers: Arc<ServerConnections>,
    reach: Reach,
    choice: Mutex<AgentChoice>,
    agent_port: Mutex<Option<Arc<LazyRemoteAgentSessionPort>>>,
    /// The inventory already obtained by the computer picker.
    offered: Option<MachineCapabilities>,
    sessions: RunSessions,
    signed_out: Option<SignedOut>,
    cloud_history: Option<CloudHistorySource>,
}

impl CloudComputerSessionPort {
    pub fn new(servers: Arc<ServerConnections>, reach: Reach, choice: AgentChoice) -> Self {
        Self {
            servers,
            reach,
            choice: Mutex::new(choice),
            agent_port: Mutex::default(),
            offered: None,
            sessions: RunSessions::new(None),
            signed_out: None,
            cloud_history: None,
        }
    }

    /// Selection and explicit refresh own discovery. A first submit, a
    /// receipt replay and a history read never wait for other CLIs.
    pub fn with_offered(mut self, providers: Option<Vec<ProviderCapability>>) -> Self {
        self.offered = providers.map(MachineCapabilities::cloud_computer);
        self
    }

    /// Enables owner-only non-waking history listing & incremental transcript
    /// reading via `/hosts/devices/{device_id}/chat-history/*` while the cloud
    /// computer is asleep (step 17g).
    pub fn with_cloud_history(
        mut self,
        client: CloudClient,
        project_id: String,
        cached_device_id: Option<String>,
    ) -> Self {
        self.cloud_history = Some(CloudHistorySource {
            client,
            project_id,
            device_id: Mutex::new(cached_device_id),
            folds: Mutex::default(),
        });
        self
    }

    /// Calls `signed_out` when a turn finds the Agent not signed in on the
    /// computer, so the apps can offer its sign-in there.
    pub fn on_signed_out(mut self, signed_out: SignedOut) -> Self {
        self.signed_out = Some(signed_out);
        self
    }

    /// The Agent this chat runs.
    pub fn agent(&self) -> String {
        self.choice.lock().unwrap().agent.clone()
    }

    /// The Agent, model and reasoning the chat runs with.
    pub fn choice(&self) -> AgentChoice {
        self.choice.lock().unwrap().clone()
    }

    /// The model and reasoning the next turns ask for.
    pub fn choose(&self, model: Option<String>, effort: Option<String>) {
        let mut choice = self.choice.lock().unwrap();
        choice.model = model;
        choice.effort = effort;
    }

    /// Request one more owner read after a settled conversation. A port
    /// that has switched to live Server runs needs a fresh history reader.
    pub fn invalidate_history(&self, session_id: &str) -> bool {
        let Some(history) = &self.cloud_history else { return false };
        if self.agent_port.lock().unwrap().is_some() { return false; }
        let mut folds = history.folds.lock().unwrap();
        folds.entry(session_id.to_owned()).or_default().refresh_requested = true;
        true
    }

    /// The computer's Server, reached on first use: this wakes the computer.
    pub fn rename_session(
        &self,
        session_id: String,
        title: String,
    ) -> Result<String, SessionPortError> {
        self.agent_port()?.rename_session(session_id, title)
    }

    fn agent_port(&self) -> Result<Arc<LazyRemoteAgentSessionPort>, SessionPortError> {
        if let Some(agent_port) = self.agent_port.lock().unwrap().clone() {
            return Ok(agent_port);
        }
        let found = (self.reach)()?;
        let agent_port = Arc::new(LazyRemoteAgentSessionPort::new(
            self.servers.clone(),
            found.folder_id,
            found.name,
        ));
        *self.agent_port.lock().unwrap() = Some(agent_port.clone());
        Ok(agent_port)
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
            None => ProviderCapability::from_catalog(
                agent.clone(),
                agent_label(&agent),
                Some(agent_icon_key(&agent)),
                vec![],
                vec![],
            ),
        }
    }
}

impl AgentSessionPort for CloudComputerSessionPort {
    /// Only the chosen Agent: the chat runs that one.
    fn capabilities(&self) -> MachineCapabilities {
        let agent = self.agent();
        let mut capabilities = self
            .offered
            .clone()
            .unwrap_or_else(|| MachineCapabilities::cloud_computer(Vec::new()));
        capabilities.machine_kind = MachineKind::Cloud;
        capabilities.supports_compute_wake = true;
        capabilities.attachments.files = false;
        // Decision D: cloud computer chats belong only to the device owner, so
        // team visibility sharing, takeover, and multi-sender controls stay off.
        capabilities.collaboration = CollaborationCapabilities {
            team_visibility: false,
            takeover: false,
            multi_sender: false,
        };
        capabilities
            .providers
            .retain(|p| p.id == agent || (is_built_in_agent(&agent) && is_built_in_agent(&p.id)));
        if capabilities.providers.is_empty() {
            capabilities.providers.push(self.catalog_entry());
        }
        capabilities
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        if let Some(agent_port) = self.agent_port.lock().unwrap().clone() {
            return agent_port.list_sessions(limit);
        }
        if let Some(history) = &self.cloud_history {
            let Some(device_id) = history.resolve_device_id()? else {
                return Ok(Vec::new());
            };
            let records = history
                .client
                .list_server_chat_sessions(&device_id, limit)
                .map_err(map_history_error)?;
            return Ok(records.iter().map(session_record_to_summary).collect());
        }
        self.agent_port()?.list_sessions(limit)
    }

    fn submit(&self, mut turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        // Desktop talks directly to Server. A missing or stale presentation index
        // must not leak a private prompt into Slack's future model context.
        if let (Some(history), Some(sid)) = (&self.cloud_history, turn.session_id.as_deref())
            && history
                .client
                .is_slack_session(&history.project_id, sid)
                .map_err(map_history_error)?
        {
            return Err(SessionPortError::conflict(
                crate::localization::t("native.chatApps.privateRequired").to_owned(),
            ));
        }
        let choice = self.choice.lock().unwrap().clone();
        let agent = choice.agent.clone();
        if turn.session_id.is_some() && turn.provider_id.as_ref().is_some_and(|id| id != &agent) {
            return Err(SessionPortError::conflict(
                "This chat is bound to another Agent.",
            ));
        }
        turn.provider_id = Some(choice.agent);
        turn.model_id = turn.model_id.or(choice.model);
        turn.effort = turn.effort.or(choice.effort);
        let run = self.agent_port()?.submit(turn)?;
        // The Server refuses a turn of a CLI nobody signed in there before it
        // runs: it fails at once.
        if run.state == DurableRunState::Failed
            && run.error_code.as_deref() == Some(UNAUTHORIZED)
            && !is_built_in_agent(&agent)
        {
            if let Some(signed_out) = &self.signed_out {
                signed_out(&agent);
            }
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unauthorized,
                tf(
                    "cloud.computer.signInNeeded",
                    &[("agent", super::catalog::agent_label(&agent).into())],
                ),
                false,
            ));
        }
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
        let run = self.agent_port()?.control(run_id, action)?;
        self.sessions.track(&run);
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let mut status = self.sessions.status(session_id);
        // A cloud port is scoped to a specific Agent, not a catalog default.
        status.runtime_id = Some(self.agent());
        if let Some(agent_port) = self.agent_port.lock().unwrap().as_ref() {
            let live = agent_port.status(session_id);
            status.record_title = live.record_title.or(status.record_title);
            status.binding_mode = live.binding_mode;
            status.loading |= live.loading;
            status.diagnostic = live.diagnostic;
        }
        if status.controls.is_empty() {
            let choice = self.choice.lock().unwrap().clone();
            let caps = self.capabilities();
            if let Some(provider) = caps.providers.first() {
                status.controls = provider.session_controls(
                    choice.model.as_deref(),
                    choice.effort.as_deref(),
                    None,
                );
            }
        }
        status
    }

    fn retry(&self) -> Result<(), SessionPortError> {
        // Retry only an already reached Server; history must not wake a machine.
        let agent_port = self
            .agent_port
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| SessionPortError::unavailable("The computer is not connected."))?;
        agent_port.retry()
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        if self.agent_port.lock().unwrap().is_none()
            && let Some(history) = &self.cloud_history
            && let Some(sid) = session_id.filter(|id| !id.is_empty())
        {
            // Serve cached display immediately if the caller is behind our
            // already-loaded revision (no extra HTTP round-trip).
            let cached = self.sessions.read_cached_display(Some(sid), after_revision);
            if !matches!(cached, DisplayRead::Unchanged) {
                return Ok(cached);
            }
            let (already_loaded, should_poll, after_seq) = {
                let mut folds = history.folds.lock().unwrap();
                match folds.get_mut(sid) {
                    Some(fold) if fold.loaded => {
                        let refresh = std::mem::take(&mut fold.refresh_requested);
                        (true, refresh || fold.has_active_turn(), fold.last_sequence)
                    }
                    _ => (false, true, 0),
                }
            };
            if already_loaded && !should_poll {
                return Ok(DisplayRead::Unchanged);
            }
            let Some(device_id) = history.resolve_device_id()? else {
                return Ok(DisplayRead::Unchanged);
            };
            // A missing transcript (including a deleted chat) is not permission
            // to provision or wake compute. Only explicit commands reach a Server.
            let page = history
                .client
                .read_server_chat_events(&device_id, sid, after_seq)
                .map_err(map_history_error)?;
            let agent = self.agent();
            let provider = &page.session.provider_id;
            if page.session.id != sid
                || provider.trim().is_empty()
                || (provider != &agent
                    && super::catalog::cloud_computer_agent(provider).as_ref() != Some(&agent))
            {
                return Err(SessionPortError::conflict(
                    "Unexpected chat or Agent in cloud history.",
                ));
            }
            self.sessions
                .install_title(sid, session_record_to_summary(&page.session).title);
            let runs = {
                let mut folds = history.folds.lock().unwrap();
                let fold = folds.entry(sid.to_owned()).or_default();
                if !fold.apply_page(&page) { return Ok(DisplayRead::Unchanged); }
                fold.runs()
            };
            self.sessions.track_history(sid, &runs);
            return Ok(self.sessions.read_cached_display(Some(sid), after_revision));
        }
        self.sessions.read_display(self, session_id, after_revision)
    }
}

/// The Server reports the session's turns as runs.
impl RunSource for CloudComputerSessionPort {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.agent_port()?.get_runs(session_id)
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.agent_port()?.poll_events(run_id, after_seq)
    }
}
