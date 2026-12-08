//! Cloud Personal BYO Channel 1 driver (`CloudByoSessionPort`) implementing
//! [`AgentSessionPort`] directly over `byo_store` + `po-agent::host::remote_byo`
//! (`spawn_personal_byo_stream_turn`), with zero GPUI dependencies and zero
//! Hosted Control Plane calls.
use super::store::{self as byo_store, ByoSessionRecord};
use crate::agent::contract::session_port::{
    AgentSessionPort, ComputeWakeState, DisplayRead, DurableRun, DurableRunState,
    MachineCapabilities, ProviderCapability, RunEvent, SessionBindingMode, SessionControlAction,
    SessionDiagnostic, SessionPortError, SessionStatus, SessionSummary, SnapshotDisplayFeed,
    SnapshotRunFeed, SubmitTurn, TeamSessionMeta,
};
use crate::agent::host::remote_byo::RemoteByoUpdate;
use crate::cloud::auth::{Broker, model::Binding};
use crate::features::cloud::agent_compute::{
    self, PersonalByoStreamHandle, cli_icon_key, cli_label, cloud_byo_installation_id,
    reasoning_effort_from_str,
};
use crate::features::session_ports::cloud_hosted::Hub;
use crate::features::session_ports::project_cloud_agent_runs_with_context;
use crate::workspace::cloud::agent::{Run, RunSnapshot, Tool, ToolResult};
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, Client as PersonalAgentClient, PersonalAgentRunRequest, ReasoningEffort,
};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// Credentials & VM-state snapshot captured on the foreground thread before a
/// Personal BYO turn executes in the background.
#[derive(Clone)]
pub struct ByoExecContext {
    pub broker_and_binding: Option<(Arc<Broker>, Binding)>,
    pub client: Option<PersonalAgentClient>,
    pub vm_known_running: bool,
}

struct ByoState {
    session_id: String,
    cli: CliAgentId,
    model: Option<String>,
    effort: Option<ReasoningEffort>,
    created_at: Option<String>,
    seed_title: Option<String>,
    provider_sessions: HashMap<CliAgentId, String>,
    runs: Vec<Run>,
    active_run_id: Option<String>,
    active_stream: Option<PersonalByoStreamHandle>,
    hydrating: bool,
    stopping: bool,
    error: Option<String>,
    next_seq: u64,
    draft: String,
}

/// Tests: starts a turn from a script instead of the user's cloud computer.
#[cfg(test)]
pub(crate) type ScriptedTurns = Arc<dyn Fn(PersonalAgentRunRequest) -> PersonalByoStreamHandle + Send + Sync>;

struct ByoCore {
    hub: Arc<Hub>,
    /// Feeds the runs' events, read back as snapshots.
    feed: SnapshotRunFeed,
    /// The chat's display, built from its runs when read.
    display: SnapshotDisplayFeed,
    #[cfg(test)]
    scripted: Mutex<Option<ScriptedTurns>>,
    actor: u64,
    state: Mutex<ByoState>,
    exec_ctx: Mutex<ByoExecContext>,
    listeners: Mutex<Vec<(u64, Arc<dyn Fn() + Send + Sync>)>>,
    next_listener: AtomicU64,
}

impl ByoCore {
    fn notify(&self) {
        let callbacks: Vec<Arc<dyn Fn() + Send + Sync>> = self
            .listeners
            .lock()
            .unwrap()
            .iter()
            .map(|(_, cb)| cb.clone())
            .collect();
        for cb in callbacks {
            cb();
        }
    }

    fn title_from(state: &ByoState) -> String {
        state
            .runs
            .first()
            .and_then(|run| {
                crate::agent::contract::display_state::clean_provisional_title(&run.prompt).or_else(
                    || {
                        let trimmed = run.prompt.trim();
                        (!trimmed.is_empty()).then(|| trimmed.chars().take(80).collect())
                    },
                )
            })
            .or_else(|| {
                state
                    .seed_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| cli_label(state.cli).to_owned())
    }

    fn persist(&self, notify_history: bool) {
        let record = {
            let s = self.state.lock().unwrap();
            let now_iso = crate::clock::now_iso();
            let now_ms = crate::clock::now_ms();
            let created_at = s.created_at.clone().unwrap_or_else(|| now_iso.clone());
            ByoSessionRecord {
                version: 1,
                session_id: s.session_id.clone(),
                project_id: self.hub.project().to_owned(),
                cli: s.cli,
                runtime_id: cloud_byo_installation_id(s.cli).to_owned(),
                model: s.model.clone(),
                reasoning_effort: s.effort,
                title: Self::title_from(&s),
                created_at,
                updated_at: now_iso,
                updated_at_ms: now_ms,
                next_seq: s.next_seq,
                provider_sessions: s.provider_sessions.clone(),
                runs: s.runs.clone(),
            }
        };
        byo_store::save(self.hub.dir(), self.hub.storage(), &record);
        if notify_history {
            self.hub.notify_history_changed();
        }
        if !record.runs.is_empty() {
            let client = self
                .exec_ctx
                .lock()
                .unwrap()
                .client
                .clone()
                .or_else(|| self.hub.personal_agent_client());
            if let Some(client) = client {
                let project_id = record.project_id.clone();
                let session_id = record.session_id.clone();
                let wire = record.to_wire();
                std::thread::spawn(move || {
                    if let Err(err) = client.upsert_session(&project_id, &session_id, &wire)
                        && !PersonalAgentClient::is_route_unsupported(&err)
                        && err.status_code() != Some(410)
                    {
                        crate::platform::diagnostics::warn(
                            "[cloud-agent] personal_agent session upsert failed",
                            serde_json::json!({
                                "project": project_id,
                                "session_id": session_id,
                                "status": err.status_code(),
                            }),
                        );
                    }
                });
            }
        }
    }
}

impl Drop for ByoCore {
    fn drop(&mut self) {
        if let Some(mut stream) = self.state.lock().unwrap().active_stream.take() {
            stream.request_stop();
        }
        self.hub.unregister_actor(self.actor);
    }
}

/// Pure Channel 1 driver for a Personal BYO Agent VM conversation
/// (`Codex`, `Claude Code`, `GitHub Copilot`).
#[derive(Clone)]
pub struct CloudByoSessionPort {
    core: Arc<ByoCore>,
}

impl CloudByoSessionPort {
    /// Tests: turns run from `start` instead of the user's cloud computer.
    #[cfg(test)]
    pub(crate) fn script_turns(&self, start: ScriptedTurns) {
        *self.core.scripted.lock().unwrap() = Some(start);
    }

    pub fn new_fresh(
        hub: Arc<Hub>,
        cli: CliAgentId,
        model: Option<String>,
        effort: Option<ReasoningEffort>,
        exec_ctx: ByoExecContext,
    ) -> Result<Self, String> {
        let session_id = format!("{}{}", byo_store::BYO_SESSION_PREFIX, uuid::Uuid::new_v4());
        let actor = hub.register_open_actor(None)?;
        Ok(Self {
            core: Arc::new(ByoCore {
                hub,
                feed: SnapshotRunFeed::default(),
                display: SnapshotDisplayFeed::default(),
                #[cfg(test)]
                scripted: Mutex::default(),
                actor,
                state: Mutex::new(ByoState {
                    session_id,
                    cli,
                    model,
                    effort,
                    created_at: None,
                    seed_title: None,
                    provider_sessions: HashMap::new(),
                    runs: Vec::new(),
                    active_run_id: None,
                    active_stream: None,
                    hydrating: false,
                    stopping: false,
                    error: None,
                    next_seq: 1,
                    draft: String::new(),
                }),
                exec_ctx: Mutex::new(exec_ctx),
                listeners: Mutex::default(),
                next_listener: AtomicU64::new(1),
            }),
        })
    }

    /// Reopens a persisted Personal BYO conversation at `0ms` with full
    /// transcript history and native `provider_sessions` intact — optionally
    /// lazily hydrating from the Cloud Control Plane when opened on another
    /// device without a local snapshot yet.
    pub fn from_restored(
        hub: Arc<Hub>,
        record: ByoSessionRecord,
        exec_ctx: ByoExecContext,
        hydrate_from_cloud: bool,
    ) -> Result<Self, String> {
        let record = record.into_restored();
        let actor = hub.register_open_actor(Some(&record.session_id))?;
        let sync_client = if hydrate_from_cloud {
            exec_ctx
                .client
                .clone()
                .or_else(|| hub.personal_agent_client())
        } else {
            None
        };
        let should_hydrate = sync_client.is_some();
        let session_id = record.session_id.clone();
        let project_id = hub.project().to_owned();
        let port = Self {
            core: Arc::new(ByoCore {
                hub,
                feed: SnapshotRunFeed::default(),
                display: SnapshotDisplayFeed::default(),
                #[cfg(test)]
                scripted: Mutex::default(),
                actor,
                state: Mutex::new(ByoState {
                    session_id: record.session_id,
                    cli: record.cli,
                    model: record.model,
                    effort: record.reasoning_effort,
                    created_at: (!record.created_at.trim().is_empty()).then_some(record.created_at),
                    seed_title: (!record.title.trim().is_empty()).then_some(record.title),
                    provider_sessions: record.provider_sessions,
                    runs: record.runs,
                    active_run_id: None,
                    active_stream: None,
                    hydrating: should_hydrate,
                    stopping: false,
                    error: None,
                    next_seq: record.next_seq,
                    draft: String::new(),
                }),
                exec_ctx: Mutex::new(exec_ctx),
                listeners: Mutex::default(),
                next_listener: AtomicU64::new(1),
            }),
        };
        if let Some(client) = sync_client {
            let core = port.core.clone();
            std::thread::spawn(move || {
                let fetched = client
                    .get_session(&project_id, &session_id)
                    .ok()
                    .flatten()
                    .and_then(ByoSessionRecord::from_wire);
                let mut hydrated_any = false;
                if let Some(remote) = fetched {
                    byo_store::save(core.hub.dir(), core.hub.storage(), &remote);
                    let mut s = core.state.lock().unwrap();
                    s.cli = remote.cli;
                    if s.model.is_none() {
                        s.model = remote.model;
                    }
                    if s.effort.is_none() {
                        s.effort = remote.reasoning_effort;
                    }
                    if !remote.created_at.trim().is_empty() {
                        s.created_at = Some(remote.created_at);
                    }
                    if !remote.title.trim().is_empty() {
                        s.seed_title = Some(remote.title);
                    }
                    for (cli, psid) in remote.provider_sessions {
                        s.provider_sessions.entry(cli).or_insert(psid);
                    }
                    if s.runs.is_empty() && s.active_run_id.is_none() {
                        s.runs = remote.runs;
                        s.next_seq = s.next_seq.max(remote.next_seq);
                    } else if !remote.runs.is_empty() {
                        let mut existing_ids: std::collections::HashSet<String> =
                            s.runs.iter().map(|r| r.id.clone()).collect();
                        let mut merged: Vec<Run> = remote
                            .runs
                            .into_iter()
                            .filter(|r| existing_ids.insert(r.id.clone()))
                            .collect();
                        merged.append(&mut s.runs);
                        s.runs = merged;
                        s.next_seq = s.next_seq.max(remote.next_seq);
                    }
                    s.hydrating = false;
                    hydrated_any = true;
                } else {
                    core.state.lock().unwrap().hydrating = false;
                }
                if hydrated_any {
                    core.hub.notify_history_changed();
                }
                core.notify();
            });
        }
        Ok(port)
    }

    /// Refreshes captured credentials / VM-running status prior to dispatching a turn.
    pub fn update_exec_context(&self, exec_ctx: ByoExecContext) {
        *self.core.exec_ctx.lock().unwrap() = exec_ctx;
    }

    pub fn cli(&self) -> CliAgentId {
        self.core.state.lock().unwrap().cli
    }

    pub fn selection(&self) -> (CliAgentId, Option<String>, Option<ReasoningEffort>) {
        let s = self.core.state.lock().unwrap();
        (s.cli, s.model.clone(), s.effort)
    }

    #[allow(dead_code)]
    pub fn is_running(&self) -> bool {
        self.core.state.lock().unwrap().active_run_id.is_some()
    }
}

impl AgentSessionPort for CloudByoSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        let cli = self.cli();
        MachineCapabilities::cloud_byo(ProviderCapability::from_catalog(
            cloud_byo_installation_id(cli),
            cli_label(cli),
            Some(cli_icon_key(cli).to_owned()),
            Vec::new(),
            Vec::new(),
        ))
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        let mut out: Vec<SessionSummary> =
            byo_store::list(self.core.hub.dir(), self.core.hub.storage())
                .into_iter()
                .map(|b| SessionSummary {
                    id: b.session_id,
                    title: Some(b.title),
                    provider_id: Some(b.runtime_id),
                    updated_at: b.updated_at,
                    ..Default::default()
                })
                .collect();
        if limit > 0 {
            out.truncate(limit);
        }
        Ok(out)
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let s = self.core.state.lock().unwrap();
        Ok(s.runs
            .iter()
            .filter(|r| session_id.is_empty() || r.session_id == session_id)
            .cloned()
            .map(crate::features::session_ports::cloud_hosted::map_run)
            .collect())
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let prompt = turn.prompt_text().trim().to_owned();
        if prompt.is_empty() {
            return Err(SessionPortError::invalid_input("Prompt cannot be empty."));
        }
        if let Some(run) = self.receipt(&turn.request_id)? {
            return Ok(run);
        }
        let exec_ctx = self.core.exec_ctx.lock().unwrap().clone();
        #[cfg(test)]
        let scripted = self.core.scripted.lock().unwrap().clone();
        #[cfg(not(test))]
        let scripted: Option<fn(PersonalAgentRunRequest) -> PersonalByoStreamHandle> = None;
        let client = exec_ctx.client.clone();
        if client.is_none() && scripted.is_none() {
            let msg = "Sign in to PuppyOne Cloud first.".to_owned();
            self.core.state.lock().unwrap().error = Some(msg.clone());
            self.core.notify();
            return Err(SessionPortError::new(
                crate::agent::contract::session_port::SessionPortErrorCode::Unauthorized,
                msg,
                false,
            ));
        };

        let project_id = self.core.hub.project().to_owned();
        let run_id = format!("byo-{}", uuid::Uuid::new_v4());
        let (cli, model, effort, session_id, provider_session_id, pending_run) = {
            let mut s = self.core.state.lock().unwrap();
            if s.active_run_id.is_some() {
                return Err(SessionPortError::conflict(
                    "A Personal BYO turn is already running.",
                ));
            }
            if let Some(m) = turn.model_id.filter(|v| !v.trim().is_empty()) {
                s.model = Some(m);
            }
            if let Some(e) = turn.effort.as_deref().and_then(reasoning_effort_from_str) {
                s.effort = Some(e);
            }
            let seq = s.next_seq;
            s.next_seq += 1;
            let now_iso = crate::clock::now_iso();
            if s.created_at.is_none() {
                s.created_at = Some(now_iso.clone());
            }
            let cli = s.cli;
            let session_id = s.session_id.clone();
            let pending_run = Run {
                id: run_id.clone(),
                project_id: project_id.clone(),
                workbench_id: None,
                agent_id: cli.as_str().to_owned(),
                session_id: session_id.clone(),
                user_id: self.core.hub.current_user().map(str::to_owned),
                sender_name: None,
                sender_avatar_url: None,
                session_visibility: None,
                session_owner_user_id: None,
                session_owner_name: None,
                request_id: turn.request_id.clone(),
                prompt: prompt.clone(),
                state: "running".to_owned(),
                sequence: seq,
                stop_requested: false,
                snapshot: RunSnapshot {
                    text: Some(String::new()),
                    code: None,
                },
                publication: None,
                tools: Some(Vec::new()),
                created_at: now_iso.clone(),
                updated_at: now_iso,
            };
            s.runs.push(pending_run.clone());
            s.active_run_id = Some(run_id.clone());
            s.stopping = false;
            s.error = None;
            s.draft.clear();
            let psid = s.provider_sessions.get(&cli).cloned();
            (
                cli,
                s.model.clone(),
                s.effort,
                session_id,
                psid,
                pending_run,
            )
        };

        self.core.hub.set_open_session(self.core.actor, &session_id);
        self.core.persist(true);
        self.core.notify();

        let request = PersonalAgentRunRequest {
            agent_id: cli,
            prompt,
            model,
            reasoning_effort: effort,
            cwd: None,
            session_id: Some(session_id),
            run_id: Some(run_id.clone()),
        };
        let handle = match (scripted, client) {
            (Some(start), _) => start(request),
            (None, Some(client)) => agent_compute::spawn_personal_byo_stream_turn(
                exec_ctx.broker_and_binding,
                client,
                project_id,
                exec_ctx.vm_known_running,
                request,
                provider_session_id,
            ),
            (None, None) => unreachable!("checked above"),
        };
        let updates_rx = handle.updates.clone();
        self.core.state.lock().unwrap().active_stream = Some(handle);

        let core = self.core.clone();
        let run_id_bg = run_id.clone();
        std::thread::spawn(move || {
            let mut saw_terminal = false;
            while let Ok(update) = updates_rx.recv_blocking() {
                let is_session_ready = matches!(update, RemoteByoUpdate::SessionReady { .. });
                let is_terminal = matches!(
                    update,
                    RemoteByoUpdate::Completed { .. }
                        | RemoteByoUpdate::Stopped { .. }
                        | RemoteByoUpdate::Failed { .. }
                );
                if is_terminal {
                    saw_terminal = true;
                }
                {
                    let mut s = core.state.lock().unwrap();
                    let mut byo_error = s.error.take();
                    let mut new_sid = None;
                    if let Some(run) = s.runs.iter_mut().find(|r| r.id == run_id_bg) {
                        new_sid = apply_byo_stream_update(run, &mut byo_error, update);
                        if is_terminal {
                            run.updated_at = crate::clock::now_iso();
                        }
                    }
                    s.error = byo_error;
                    if let Some(sid) = new_sid {
                        s.provider_sessions.insert(cli, sid);
                    }
                    if is_terminal && s.active_run_id.as_deref() == Some(run_id_bg.as_str()) {
                        s.active_run_id = None;
                        s.active_stream = None;
                        s.stopping = false;
                    }
                }
                if is_session_ready || is_terminal {
                    core.persist(is_terminal);
                }
                core.notify();
                if is_terminal {
                    break;
                }
            }
            if !saw_terminal {
                {
                    let mut s = core.state.lock().unwrap();
                    if let Some(run) = s.runs.iter_mut().find(|r| r.id == run_id_bg)
                        && run.state == "running"
                    {
                        run.state = "failed".to_owned();
                        run.updated_at = crate::clock::now_iso();
                        let msg = "Personal Agent stream disconnected unexpectedly.".to_owned();
                        if run
                            .snapshot
                            .text
                            .as_deref()
                            .is_none_or(|t| t.trim().is_empty())
                        {
                            run.snapshot.text = Some(msg.clone());
                        }
                        s.error = Some(msg);
                    }
                    if s.active_run_id.as_deref() == Some(run_id_bg.as_str()) {
                        s.active_run_id = None;
                        s.active_stream = None;
                        s.stopping = false;
                    }
                }
                core.persist(true);
                core.notify();
            }
        });

        Ok(crate::features::session_ports::cloud_hosted::map_run(
            pending_run,
        ))
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        let s = self.core.state.lock().unwrap();
        Ok(s.runs
            .iter()
            .find(|r| r.request_id == request_id)
            .cloned()
            .map(crate::features::session_ports::cloud_hosted::map_run))
    }

    /// The run read back from the personal transcript, one event per change.
    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let current = {
            let s = self.core.state.lock().unwrap();
            s.runs
                .iter()
                .find(|r| r.id == run_id || r.request_id == run_id)
                .cloned()
                .map(crate::features::session_ports::cloud_hosted::map_run)
        };
        let current =
            current.ok_or_else(|| SessionPortError::not_found("No such run in this chat."))?;
        Ok(self.core.feed.read(run_id, &current, after_seq))
    }

    fn control(
        &self,
        _: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                let (run_id, needs_legacy_http_stop) = {
                    let mut s = self.core.state.lock().unwrap();
                    let Some(run_id) = s.active_run_id.clone() else {
                        return Ok(DurableRun::default());
                    };
                    if s.stopping {
                        return Ok(DurableRun::default());
                    }
                    s.stopping = true;
                    if let Some(run) = s.runs.iter_mut().find(|r| r.id == run_id) {
                        run.stop_requested = true;
                    }
                    let legacy = s
                        .active_stream
                        .as_mut()
                        .map(PersonalByoStreamHandle::request_stop)
                        .unwrap_or(true);
                    (run_id, legacy)
                };
                self.core.notify();
                if needs_legacy_http_stop
                    && let Some(client) = self.core.exec_ctx.lock().unwrap().client.clone()
                {
                    let project_id = self.core.hub.project().to_owned();
                    let core = self.core.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = client.stop_run(&project_id, &run_id) {
                            let mut s = core.state.lock().unwrap();
                            s.stopping = false;
                            s.error = Some(format!("Failed to stop Personal Agent run: {err:?}"));
                            drop(s);
                            core.notify();
                        }
                    });
                }
                Ok(DurableRun {
                    state: DurableRunState::Stopped,
                    ..Default::default()
                })
            }
            SessionControlAction::SetControls { model, effort, .. } => {
                {
                    let mut s = self.core.state.lock().unwrap();
                    if let Some(m) = model {
                        s.model = Some(m);
                    }
                    if let Some(e) = effort.as_deref() {
                        s.effort = reasoning_effort_from_str(e);
                    }
                }
                self.core.persist(false);
                self.core.notify();
                Ok(DurableRun::default())
            }
            _ => Err(SessionPortError::unsupported(
                "Action not supported by Personal BYO session.",
            )),
        }
    }

    fn status(&self, _session_id: Option<&str>) -> SessionStatus {
        let s = self.core.state.lock().unwrap();
        let running = s.active_run_id.is_some();
        let diagnostic = s.error.clone().map(|msg| SessionDiagnostic {
            label_key: None,
            summary: msg,
            status_code: None,
            error_code: None,
            request_id: None,
            lines: Vec::new(),
            retryable: false,
            blocking: true,
        });
        SessionStatus {
            session_id: Some(s.session_id.clone()),
            title_hint: Some(ByoCore::title_from(&s)),
            runtime_id: Some(cloud_byo_installation_id(s.cli).to_owned()),
            runtime_label: Some(cli_label(s.cli).to_owned()),
            runtime_icon_key: Some(cli_icon_key(s.cli).to_owned()),
            binding_mode: SessionBindingMode::BoundNew {
                runtime_id: cloud_byo_installation_id(s.cli).to_owned(),
            },
            runs_empty: s.runs.is_empty(),
            loading: s.hydrating,
            submitting: false,
            running,
            stopping: s.stopping,
            resolving: false,
            taking_over: false,
            reconnecting: false,
            wake_state: ComputeWakeState::Live,
            can_release: !running,
            pending_request_id: None,
            pending_prompt: None,
            draft_override: None,
            team: TeamSessionMeta::default(),
            diagnostic,
            exceptional_state: None,
            exceptional_code: None,
            controls: Vec::new(),
            commands: Vec::new(),
            waiting_approval: false,
            waiting_question: false,
            engine: None,
            reference_previews: Vec::new(),
        }
    }

    fn read_display(
        &self,
        _session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        let display = {
            let s = self.core.state.lock().unwrap();
            project_cloud_agent_runs_with_context(&s.runs, self.core.hub.current_user(), false)
        };
        self.core.display.publish(&display);
        Ok(self.core.display.read(after_revision))
    }

    fn subscribe_wake(
        &self,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.core.next_listener.fetch_add(1, Ordering::SeqCst);
        self.core.listeners.lock().unwrap().push((id, wake));
        let core = self.core.clone();
        Some(Box::new(move || {
            core.listeners.lock().unwrap().retain(|(k, _)| *k != id);
        }))
    }

    fn has_live_compute(&self) -> bool {
        // Personal BYO runs inside the user's own Personal Agent VM — never
        // wakes the Hosted Cloud sandbox.
        true
    }

    fn project_id(&self) -> Option<String> {
        Some(self.core.hub.project().to_owned())
    }

    fn sync_draft(&self, draft: &str, _mentions: &[crate::agent::contract::dto::PromptMention]) {
        self.core.state.lock().unwrap().draft = draft.to_owned();
    }

    fn close_session(&self) {
        if let Some(mut stream) = self.core.state.lock().unwrap().active_stream.take() {
            stream.request_stop();
        }
    }
}

/// Projects one live [`RemoteByoUpdate`] into a synthetic Cloud [`Run`] so
/// streaming deltas, structured tool cards, errors, and provider session ids
/// render incrementally inside the unified transcript.
pub(crate) fn apply_byo_stream_update(
    run: &mut Run,
    byo_error: &mut Option<String>,
    update: RemoteByoUpdate,
) -> Option<String> {
    match update {
        RemoteByoUpdate::SessionReady {
            provider_session_id,
        } => Some(provider_session_id),
        RemoteByoUpdate::AssistantDelta(delta) => {
            let text = run.snapshot.text.get_or_insert_with(String::new);
            text.push_str(&delta);
            None
        }
        RemoteByoUpdate::AssistantCompleted(text) => {
            if !text.is_empty() {
                run.snapshot.text = Some(text);
            }
            None
        }
        RemoteByoUpdate::ToolStarted {
            call_id,
            name,
            input,
        } => {
            let tools = run.tools.get_or_insert_with(Vec::new);
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == call_id) {
                if !name.is_empty() {
                    existing.name = name;
                }
                if !input.is_null() {
                    existing.input = input;
                }
                if existing.state != "completed" {
                    existing.state = "executing".to_owned();
                }
            } else {
                tools.push(Tool {
                    call_id,
                    name,
                    input,
                    state: "executing".to_owned(),
                    result: None,
                });
            }
            None
        }
        RemoteByoUpdate::ToolCompleted {
            call_id,
            name,
            output,
            is_error,
        } => {
            let tools = run.tools.get_or_insert_with(Vec::new);
            let result = Some(ToolResult {
                content: output
                    .map(|text| vec![serde_json::json!({ "type": "text", "text": text })])
                    .unwrap_or_default(),
                is_error,
                details: None,
            });
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == call_id) {
                existing.state = "completed".to_owned();
                existing.result = result;
            } else {
                tools.push(Tool {
                    call_id,
                    name,
                    input: serde_json::Value::Null,
                    state: "completed".to_owned(),
                    result,
                });
            }
            None
        }
        RemoteByoUpdate::Completed {
            text,
            provider_session_id,
        } => {
            run.state = "succeeded".to_owned();
            if !text.is_empty() || run.snapshot.text.as_deref().is_none_or(str::is_empty) {
                run.snapshot.text = Some(text);
            }
            provider_session_id
        }
        RemoteByoUpdate::Stopped {
            text,
            provider_session_id,
        } => {
            run.state = "stopped".to_owned();
            if !text.is_empty() {
                run.snapshot.text = Some(text);
            }
            provider_session_id
        }
        RemoteByoUpdate::Failed {
            message,
            partial_text,
            provider_session_id,
        } => {
            run.state = "failed".to_owned();
            if !partial_text.trim().is_empty() {
                run.snapshot.text = Some(partial_text);
            } else {
                run.snapshot.text = Some(message.clone());
            }
            *byo_error = Some(message);
            provider_session_id
        }
    }
}
