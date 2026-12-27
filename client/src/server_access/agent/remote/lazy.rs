//! [`LazyRemoteAgentSessionPort`]: a chat on another computer that opens
//! before the computer answers, unified over [`AgentClient::remote_ssh`].
use crate::agent::contract::session_port::{
    AgentCatalogMode, AgentSessionPort, DisplayRead, DurableRun, MachineCapabilities, RunEvent,
    RunSource, SessionCommand, SessionCommandOutcome, SessionControlAction, SessionPortError,
    SessionStatus, SessionSummary, SubmitTurn,
};
use crate::server_access::agent::channel::AgentClient;
use crate::server_access::connections::{ServerConnections, runtime};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Zero-blocking lazy [`AgentSessionPort`] wrapper over [`AgentClient::remote_ssh`].
///
/// Instantiated synchronously on the UI thread (`0ms`) when opening a remote
/// computer's session in ADE View; lazily opens Channel 1 over SSH on the
/// controller's background worker thread, reconnects cleanly after transient
/// drops, and formats `app_not_running` into a localized message naming the
/// remote computer without touching Channel 2 file access.
#[derive(Clone)]
pub struct LazyRemoteAgentSessionPort {
    inner: AgentClient,
    // Shared by all views of this chat. A slow or offline peer must never
    // cause a second discovery for every render or retained-tab snapshot.
    discovery: Arc<Mutex<Discovery>>,
    draft: Option<RemoteSelection>,
    reply: Arc<Mutex<Option<RemoteSelection>>>,
}

/// IDs are opaque Server values. Never derive an execution target from a display label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSelection {
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

impl RemoteSelection {
    /// Only a fresh draft may take an unambiguous default. A disappearing
    /// selection is not a request to run a different Agent.
    pub fn sole_default(caps: &MachineCapabilities) -> Option<Self> {
        let [provider] = caps.providers.as_slice() else {
            return None;
        };
        let model = provider
            .resolved_models()
            .into_iter()
            .find(|m| m.is_default);
        Some(Self {
            provider: provider.id.clone(),
            effort: model
                .as_ref()
                .and_then(|m| m.effective_default_effort().map(str::to_owned)),
            model: model.map(|m| m.id),
            mode: None,
        })
    }

    pub fn validate(&self, caps: &MachineCapabilities) -> Result<(), SessionPortError> {
        let provider = caps
            .providers
            .iter()
            .find(|p| p.id == self.provider)
            .ok_or_else(|| {
                SessionPortError::invalid_input(
                    "This Agent is no longer available. Choose an Agent again.",
                )
            })?;
        if self
            .mode
            .as_ref()
            .is_some_and(|mode| !provider.modes.contains(mode))
        {
            return Err(SessionPortError::invalid_input(
                "Choose a supported Agent mode.",
            ));
        }
        if let Some(model) = &self.model {
            let models = provider.resolved_models();
            let selected = models.iter().find(|m| &m.id == model).ok_or_else(|| {
                SessionPortError::invalid_input(
                    "This model is no longer available. Choose another model.",
                )
            })?;
            if self
                .effort
                .as_ref()
                .is_some_and(|e| !selected.reasoning_efforts.contains(e))
            {
                return Err(SessionPortError::invalid_input(
                    "Choose a supported reasoning effort.",
                ));
            }
        } else if self.effort.is_some() {
            return Err(SessionPortError::invalid_input(
                "Choose a model before setting reasoning effort.",
            ));
        }
        Ok(())
    }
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

    pub fn rename_session(
        &self,
        session_id: String,
        title: String,
    ) -> Result<String, SessionPortError> {
        self.inner.rename_session(session_id, title)
    }

    pub fn new(servers: Arc<ServerConnections>, folder_id: String, device_name: String) -> Self {
        Self {
            inner: AgentClient::remote_ssh(servers, folder_id, device_name),
            discovery: Arc::default(),
            draft: None,
            reply: Arc::default(),
        }
    }

    pub fn with_selection(mut self, choice: RemoteSelection) -> Self {
        self.inner.select_provider(choice.provider.clone());
        self.draft = Some(choice);
        self
    }

    pub fn with_saved_model(self, mut choice: RemoteSelection) -> Self {
        choice.mode = None;
        *self.reply.lock().unwrap() = Some(choice);
        self
    }

    /// A saved chat pins its runtime. Only model and effort can change on a reply.
    /// The exact choice is checked against the folder's catalog on the submit worker.
    pub fn choose_reply(&self, choice: RemoteSelection) -> bool {
        if choice.model.as_deref().is_none_or(|m| m.trim().is_empty())
            || choice.mode.is_some()
            || self.inner.bound_session_id().is_none()
            || self.inner.chat_runtime().as_deref() != Some(&choice.provider)
        {
            return false;
        }
        *self.reply.lock().unwrap() = Some(choice);
        true
    }

    pub fn catalog(
        &self,
        refresh: bool,
    ) -> Result<crate::server_access::agent::channel::AgentCatalogStream, SessionPortError> {
        self.inner
            .agent_catalog(AgentCatalogMode::Detailed, refresh)
    }
}

impl AgentSessionPort for LazyRemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        let mut state = self.discovery.lock().unwrap();
        if let Some(caps) = self.inner.cached_capabilities() {
            return caps;
        }
        if self.inner.restoring() {
            return MachineCapabilities::remote_computer(Vec::new());
        }
        if !state.pending
            && state
                .retry_at
                .is_none_or(|deadline| Instant::now() >= deadline)
        {
            state.pending = true;
            let port = self.clone();
            runtime().spawn_blocking(move || {
                // discover publishes the result and wakes subscribed views.
                let result = port.inner.discover(false);
                let mut state = port.discovery.lock().unwrap();
                state.pending = false;
                state.retry_at = result
                    .err()
                    .map(|_| Instant::now() + Duration::from_secs(10));
            });
        }
        MachineCapabilities::remote_computer(Vec::new())
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.inner.list_sessions(limit)
    }

    fn submit(&self, mut turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        // A sleeping cloud computer serves its history without a live Server.
        // Verify the binding on this worker when it first wakes for a turn.
        if let Some(sid) = turn.session_id.as_deref() {
            if self.inner.bound_session_id().is_none() {
                self.inner
                    .open_saved_session(sid, turn.provider_id.as_deref())?;
            }
            let reply = self.reply.lock().unwrap().clone();
            if let Some(choice) = reply {
                if self.inner.chat_runtime().as_deref() != Some(&choice.provider) {
                    return Err(SessionPortError::conflict("This chat belongs to another Agent."));
                }
                choice.validate(&self.catalog(false)?.capabilities)?;
                if let Some(model) = choice.model {
                    self.inner.select_reply_model(model, choice.effort);
                    turn.model_id = None;
                    turn.effort = None;
                }
            }
        } else if self.inner.bound_session_id().is_none() {
            // Summary carries listings, not runnable providers. Recheck the exact choice
            // on the worker before the first turn, including after a catalog invalidation.
            if let Some(choice) = &self.draft {
                if turn
                    .provider_id
                    .as_ref()
                    .is_some_and(|p| p != &choice.provider)
                {
                    return Err(SessionPortError::conflict(
                        "This draft belongs to another Agent.",
                    ));
                }
                choice.validate(&self.catalog(false)?.capabilities)?;
                turn.provider_id = Some(choice.provider.clone());
                turn.model_id.clone_from(&choice.model);
                turn.effort.clone_from(&choice.effort);
                if turn.mode_id.is_none() {
                    turn.mode_id.clone_from(&choice.mode);
                }
            } else if turn.provider_id.is_none() {
                let catalog = self.catalog(false)?;
                let Some(only) = RemoteSelection::sole_default(&catalog.capabilities) else {
                    return Err(SessionPortError::invalid_input(
                        "Choose an Agent before starting a chat.",
                    ));
                };
                turn.provider_id = Some(only.provider);
            }
            if let Some(id) = &turn.provider_id {
                // Explicit VM choices have their own admission path (including sign-in errors).
                self.inner.select_provider(id);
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

    fn subscribe_wake(
        &self,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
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
