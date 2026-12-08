//! Unified Channel 1 session controller (`UnifiedSessionController`) backed
//! strictly by `Arc<dyn AgentSessionPort>`.
//!
//! Works identically across Local (`This Computer`), Remote Host (`Other
//! Computer` over `russh`), Cloud Hosted (`cloud-pi`), and Cloud Personal BYO
//! (`Codex` / `Claude Code` / `OpenCode` / `Pi` over `execd`) with zero
//! machine-specific transport branches.
#![allow(dead_code)]
use crate::agent::contract::dto::{AgentProjection, PromptMention};
use crate::agent::contract::session_port::{
    AgentSessionPort, CommandReply, ComputeWakeState, DurableRun, DurableRunState,
    InputPart, MachineCapabilities, QuestionAnswerEntry,
    SessionBackendSnapshot, SessionBindingMode, SessionClosePolicy, SessionCommand,
    SessionCommandOutcome, SessionControlAction,
    SessionPortError, SessionVisibility, SubmitTurn, TeamSessionMeta,
    apply_run_event, project_durable_runs,
};
use crate::wake::Wake;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use super::state::UnifiedSessionState;

/// Minimum backoff when a non-long-polling backend returns an empty poll immediately.
/// Long-polling backends (Remote Host `russh`, Local `Condvar`, Cloud SSE) return
/// immediately on live deltas or after their server timeout, adding zero extra delay.
const EMPTY_POLL_BACKOFF: Duration = Duration::from_millis(25);

struct ControllerCore {
    port: Mutex<Arc<dyn AgentSessionPort>>,
    /// The last machine-written draft revision this client adopted.
    adopted_draft: Mutex<u64>,
    wake_subscription: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    state: Mutex<UnifiedSessionState>,
    cursors: Mutex<HashMap<String, u64>>,
    wake: Wake,
    closed: AtomicBool,
}

impl ControllerCore {
    fn current_port(&self) -> Arc<dyn AgentSessionPort> {
        self.port.lock().unwrap().clone()
    }

    fn attach_wake_subscription(&self, port: &Arc<dyn AgentSessionPort>) {
        if let Some(unsub) = self.wake_subscription.lock().unwrap().take() {
            unsub();
        }
        let wake = self.wake.clone();
        let next = port.subscribe_wake(Arc::new(move || wake.notify()));
        *self.wake_subscription.lock().unwrap() = next;
    }

    fn patch(&self, edit: impl FnOnce(&mut UnifiedSessionState)) {
        edit(&mut self.state.lock().unwrap());
        self.wake.notify();
    }

    fn upsert_run(&self, run: DurableRun) {
        let seq = run.sequence;
        let run_id = run.id.clone();
        self.patch(|s| {
            if s.session_id.is_none() && !run.session_id.is_empty() {
                s.session_id = Some(run.session_id.clone());
            }
            if run.visibility == SessionVisibility::Project {
                s.shared = true;
                s.team.visibility = SessionVisibility::Project;
            }
            if s.owner_user_id.is_none() && run.sender_id.is_some() {
                s.owner_user_id = run.sender_id.clone();
                s.owner_name = run.sender_name.clone();
                s.team.owner_user_id = run.sender_id.clone();
                s.team.owner_name = run.sender_name.clone();
            }
            if let Some(existing) = s.runs.iter_mut().find(|r| r.id == run.id) {
                *existing = run;
            } else {
                s.runs.push(run);
            }
            s.runs_empty = s.runs.is_empty();
        });
        let mut cursors = self.cursors.lock().unwrap();
        let entry = cursors.entry(run_id).or_insert(0);
        if seq > *entry {
            *entry = seq;
        }
    }

    fn poll_until_settled(self: &Arc<Self>, port: Arc<dyn AgentSessionPort>, run_id: &str) {
        // Reactive drivers that supply `live_snapshot` push updates via `subscribe_wake`
        // directly; skip polling loop when the driver already owns its event stream.
        if port.live_snapshot().is_some() {
            return;
        }
        while !self.closed.load(Ordering::SeqCst) {
            let after_seq = self
                .cursors
                .lock()
                .unwrap()
                .get(run_id)
                .copied()
                .unwrap_or(0);
            let started = Instant::now();
            let events = match port.poll_events(run_id, after_seq) {
                Ok(events) => events,
                Err(err) => {
                    self.patch(|s| s.error = Some(err));
                    return;
                }
            };
            if events.is_empty() {
                let settled = self
                    .state
                    .lock()
                    .unwrap()
                    .runs
                    .iter()
                    .find(|r| r.id == run_id)
                    .is_none_or(|r| {
                        r.state.is_terminal() || r.state == DurableRunState::WaitingApproval
                    });
                if settled || self.closed.load(Ordering::SeqCst) {
                    return;
                }
                let elapsed = started.elapsed();
                if elapsed < EMPTY_POLL_BACKOFF {
                    std::thread::sleep(EMPTY_POLL_BACKOFF - elapsed);
                }
                continue;
            }
            let mut mutated = false;
            let mut max_seq = after_seq;
            let mut reached_pause_or_end = false;
            {
                let mut state = self.state.lock().unwrap();
                if let Some(run) = state.runs.iter_mut().find(|r| r.id == run_id) {
                    for event in &events {
                        if event.seq > max_seq {
                            max_seq = event.seq;
                        }
                        if apply_run_event(run, event) {
                            mutated = true;
                        }
                    }
                    reached_pause_or_end =
                        run.state.is_terminal() || run.state == DurableRunState::WaitingApproval;
                }
            }
            self.cursors
                .lock()
                .unwrap()
                .insert(run_id.to_owned(), max_seq);
            if mutated {
                self.wake.notify();
            }
            if reached_pause_or_end {
                return;
            }
        }
    }

    /// Adopts a draft the machine wrote itself, once per revision.
    fn adopt_draft_override(&self, live: &SessionBackendSnapshot) {
        let Some(over) = live.draft_override.as_ref() else {
            return;
        };
        let mut adopted = self.adopted_draft.lock().unwrap();
        if over.revision <= *adopted {
            return;
        }
        *adopted = over.revision;
        let mut state = self.state.lock().unwrap();
        state.draft = over.text.clone();
        state.draft_mentions = over.mentions.clone();
    }

    fn merge_live_snapshot(
        base: &UnifiedSessionState,
        live: SessionBackendSnapshot,
    ) -> UnifiedSessionState {
        let mut merged = base.clone();
        merged.has_live_snapshot = true;
        if live.session_id.is_some() {
            merged.session_id = live.session_id;
        }
        merged.title_hint = live.title_hint;
        if live.runtime_id.is_some() {
            merged.selected_provider_id = live.runtime_id;
        }
        merged.runtime_label_override = live.runtime_label;
        merged.runtime_icon_override = live.runtime_icon_key;
        merged.binding_mode = live.binding_mode;
        merged.runs_empty = live.runs_empty;
        merged.loading = live.loading;
        merged.submitting = live.submitting;
        merged.running_live = live.running;
        merged.stopping = live.stopping;
        merged.resolving = live.resolving;
        merged.taking_over = live.taking_over;
        merged.reconnecting = live.reconnecting;
        merged.wake_state = live.wake_state;
        merged.can_release = live.can_release;
        merged.pending_request_id = live.pending_request_id;
        merged.pending_prompt = live.pending_prompt;
        merged.shared = live.team.is_shared();
        if live.team.owner_user_id.is_some() {
            merged.owner_user_id = live.team.owner_user_id.clone();
        }
        if live.team.owner_name.is_some() {
            merged.owner_name = live.team.owner_name.clone();
        }
        merged.team = live.team;
        merged.diagnostic = live.diagnostic;
        merged.exceptional_state = live.exceptional_state;
        merged.exceptional_code = live.exceptional_code;
        merged.controls = live.controls;
        merged.commands = live.commands;
        merged.waiting_approval_live = live.waiting_approval;
        merged.waiting_question_live = live.waiting_question;
        merged.engine = live.engine.map(|mut engine| {
            engine.draft = merged.draft.clone();
            engine.draft_mentions = merged.draft_mentions.clone();
            engine
        });
        merged.reference_previews = live.reference_previews;
        merged
    }
}

/// Machine-neutral Channel 1 session controller driving Local, Remote Host,
/// Cloud Hosted, and Cloud Personal BYO sessions identically through
/// [`AgentSessionPort`].
#[derive(Clone)]
pub struct UnifiedSessionController {
    core: Arc<ControllerCore>,
}

impl UnifiedSessionController {
    pub fn new(
        port: Arc<dyn AgentSessionPort>,
        session_id: Option<String>,
        current_user_id: Option<String>,
        wake: Wake,
    ) -> Self {
        let capabilities = port.capabilities();
        let selected_provider_id = capabilities.providers.first().map(|p| p.id.clone());
        let state = UnifiedSessionState {
            capabilities,
            session_id,
            title_hint: None,
            selected_provider_id,
            runtime_label_override: None,
            runtime_icon_override: None,
            binding_mode: SessionBindingMode::Unbound,
            selected_model_id: None,
            selected_effort: None,
            selected_mode_id: None,
            runs: Vec::new(),
            runs_empty: true,
            draft: String::new(),
            draft_mentions: Vec::new(),
            pending_request_id: None,
            pending_prompt: None,
            shared: false,
            current_user_id,
            owner_user_id: None,
            owner_name: None,
            team: TeamSessionMeta::default(),
            submitting: false,
            loading: false,
            running_live: false,
            stopping: false,
            resolving: false,
            taking_over: false,
            reconnecting: false,
            wake_state: ComputeWakeState::Live,
            can_release: true,
            waiting_approval_live: false,
            waiting_question_live: false,
            controls: Vec::new(),
            commands: Vec::new(),
            diagnostic: None,
            exceptional_state: None,
            exceptional_code: None,
            error: None,
            has_live_snapshot: false,
            engine: None,
            reference_previews: Vec::new(),
        };
        let core = Arc::new(ControllerCore {
            port: Mutex::new(port.clone()),
            adopted_draft: Mutex::new(0),
            wake_subscription: Mutex::default(),
            state: Mutex::new(state),
            cursors: Mutex::default(),
            wake,
            closed: AtomicBool::new(false),
        });
        core.attach_wake_subscription(&port);
        Self { core }
    }

    pub fn port(&self) -> Arc<dyn AgentSessionPort> {
        self.core.current_port()
    }

    /// Atomically switches the underlying [`AgentSessionPort`] on an unstarted
    /// tab (e.g. when a user selects a Personal BYO CLI from the Cloud picker
    /// on a blank Cloud draft), refreshing capabilities and wake subscriptions.
    pub fn switch_port(&self, next_port: Arc<dyn AgentSessionPort>) {
        let next_caps = next_port.capabilities();
        let next_provider = next_caps.providers.first().map(|p| p.id.clone());
        {
            let mut slot = self.core.port.lock().unwrap();
            *slot = next_port.clone();
        }
        self.core.attach_wake_subscription(&next_port);
        self.core.cursors.lock().unwrap().clear();
        *self.core.adopted_draft.lock().unwrap() = 0;
        self.core.patch(|s| {
            s.capabilities = next_caps;
            s.selected_provider_id = next_provider;
            s.error = None;
            s.diagnostic = None;
        });
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        self.core.current_port().capabilities()
    }

    pub fn has_live_compute(&self) -> bool {
        self.core.current_port().has_live_compute()
    }

    pub fn project_id(&self) -> Option<String> {
        self.core.current_port().project_id()
    }

    pub fn snapshot(&self) -> UnifiedSessionState {
        let port = self.core.current_port();
        let live = port.live_snapshot();
        if let Some(live) = live.as_ref() {
            self.core.adopt_draft_override(live);
        }
        let mut base = self.core.state.lock().unwrap().clone();
        base.capabilities = port.capabilities();
        if let Some(live) = live {
            ControllerCore::merge_live_snapshot(&base, live)
        } else {
            base.can_release = !base.submitting;
            base
        }
    }

    pub fn projection(&self) -> AgentProjection {
        let port = self.core.current_port();
        if let Some(live) = port.live_snapshot() {
            return live.projection;
        }
        let state = self.core.state.lock().unwrap();
        project_durable_runs(&state.runs, state.current_user_id.as_deref())
    }

    pub fn can_release(&self) -> bool {
        self.snapshot().can_release
    }

    pub fn close_policy(&self) -> SessionClosePolicy {
        self.capabilities().close_policy
    }

    pub fn set_draft(&self, draft: String) {
        self.set_draft_document(draft, Vec::new());
    }

    /// Sets the draft with its reference spans (`mentions`).
    pub fn set_draft_document(&self, draft: String, mentions: Vec<PromptMention>) {
        let port = self.core.current_port();
        port.sync_draft(&draft, &mentions);
        self.core.patch(|s| {
            s.draft = draft;
            s.draft_mentions = mentions;
        });
    }

    /// The folder on the machine the session works in, when readable here.
    pub fn workspace_root(&self) -> Option<String> {
        self.core.current_port().workspace_root()
    }

    /// Runs a session-level command on the machine; its outcome arrives on
    /// the returned channel.
    pub fn command(
        &self,
        command: SessionCommand,
    ) -> async_channel::Receiver<Result<SessionCommandOutcome, SessionPortError>> {
        let (reply, outcome) = async_channel::bounded(1);
        let port = self.core.current_port();
        // The answer goes to the caller only: what the command changed
        // reaches the chat as the machine's own state change.
        let answer: CommandReply = Box::new(move |result| {
            let _ = reply.try_send(result);
        });
        if port.calls_return_at_once() {
            port.send_command(command, answer);
        } else {
            std::thread::spawn(move || port.send_command(command, answer));
        }
        outcome
    }

    /// Runs `work` (which calls the port) on this thread when the port only
    /// queues work, otherwise on a worker thread.
    fn dispatch(&self, work: impl FnOnce() + Send + 'static) {
        if self.core.current_port().calls_return_at_once() {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    pub fn set_provider(&self, provider_id: Option<String>) {
        self.core.patch(|s| s.selected_provider_id = provider_id);
    }

    pub fn set_controls(
        &self,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    ) {
        self.core.patch(|s| {
            if model.is_some() {
                s.selected_model_id = model.clone();
            }
            if effort.is_some() {
                s.selected_effort = effort.clone();
            }
            if mode.is_some() {
                s.selected_mode_id = mode.clone();
            }
        });
        let port = self.core.current_port();
        let target = self
            .snapshot()
            .session_id
            .unwrap_or_default();
        let core = self.core.clone();
        self.dispatch(move || {
            let _ = port.control(
                &target,
                SessionControlAction::SetControls {
                    model,
                    effort,
                    mode,
                },
            );
            core.wake.notify();
        });
    }

    pub fn dismiss_error(&self) {
        self.core.patch(|s| {
            s.error = None;
            s.diagnostic = None;
        });
    }

    pub fn retry(&self) {
        let port = self.core.current_port();
        let core = self.core.clone();
        self.dispatch(move || {
            if let Err(err) = port.retry() {
                core.patch(|s| s.error = Some(err));
            } else {
                core.patch(|s| s.error = None);
            }
        });
    }

    pub fn set_shared(&self, shared: bool) {
        let snap = self.snapshot();
        if !snap.capabilities.collaboration.team_visibility {
            return;
        }
        self.core.patch(|s| {
            s.shared = shared;
            s.team.visibility = if shared {
                SessionVisibility::Project
            } else {
                SessionVisibility::Private
            };
        });
        let port = self.core.current_port();
        let sid = snap.session_id.unwrap_or_default();
        let visibility = if shared {
            SessionVisibility::Project
        } else {
            SessionVisibility::Private
        };
        if sid.is_empty() && port.live_snapshot().is_none() {
            return;
        }
        let core = self.core.clone();
        self.dispatch(move || {
            if let Err(err) = port.control(&sid, SessionControlAction::SetVisibility { visibility }) {
                core.patch(|s| s.error = Some(err));
            }
        });
    }

    /// Loads durable runs for the bound `session_id` and resumes cursor
    /// streaming if the latest run is still active.
    pub fn hydrate(&self) {
        let port = self.core.current_port();
        if port.live_snapshot().is_some() {
            return;
        }
        let Some(session_id) = self.core.state.lock().unwrap().session_id.clone() else {
            return;
        };
        self.core.patch(|s| {
            s.loading = true;
            s.error = None;
        });
        let core = self.core.clone();
        self.dispatch(move || match port.get_runs(&session_id) {
            Ok(runs) => {
                let resume_run = runs
                    .last()
                    .filter(|r| r.state.is_active() && r.state != DurableRunState::WaitingApproval)
                    .map(|r| r.id.clone());
                {
                    let mut cursors = core.cursors.lock().unwrap();
                    for run in &runs {
                        cursors.insert(run.id.clone(), run.sequence);
                    }
                }
                core.patch(|s| {
                    s.loading = false;
                    s.runs_empty = runs.is_empty();
                    s.runs = runs;
                    if let Some(first) = s.runs.first() {
                        s.shared = first.visibility == SessionVisibility::Project;
                        s.team.visibility = first.visibility;
                        if s.owner_user_id.is_none() {
                            s.owner_user_id = first.sender_id.clone();
                            s.owner_name = first.sender_name.clone();
                            s.team.owner_user_id = first.sender_id.clone();
                            s.team.owner_name = first.sender_name.clone();
                        }
                    }
                });
                if let Some(run_id) = resume_run {
                    core.poll_until_settled(port, &run_id);
                }
            }
            Err(err) => {
                core.patch(|s| {
                    s.loading = false;
                    s.error = Some(err);
                });
            }
        });
    }

    /// Validates and submits a multimodal [`SubmitTurn`] with a fresh
    /// idempotency UUID, then streams cursor-ordered events until settled.
    pub fn submit(&self, parts: Vec<InputPart>) -> Result<String, SessionPortError> {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let visibility = snap.capabilities.collaboration.team_visibility.then_some({
            if snap.shared {
                SessionVisibility::Project
            } else {
                SessionVisibility::Private
            }
        });
        let turn = SubmitTurn {
            mentions: snap.draft_mentions.clone(),
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: snap.session_id.clone(),
            provider_id: snap.selected_provider_id.clone(),
            model_id: snap.selected_model_id.clone(),
            effort: snap.selected_effort.clone(),
            mode_id: snap.selected_mode_id.clone(),
            visibility,
            parts,
        };
        turn.validate_for(&snap.capabilities)?;
        let request_id = turn.request_id.clone();
        self.core.patch(|s| {
            s.submitting = true;
            s.draft.clear();
            s.draft_mentions.clear();
            s.error = None;
        });
        port.sync_draft("", &[]);
        let core = self.core.clone();
        let reactive = port.live_snapshot().is_some();
        self.dispatch(move || match port.submit(turn) {
            Ok(run) => {
                if reactive {
                    core.patch(|s| s.submitting = false);
                    return;
                }
                let run_id = run.id.clone();
                let should_poll =
                    run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                core.upsert_run(run);
                core.patch(|s| s.submitting = false);
                if should_poll {
                    core.poll_until_settled(port, &run_id);
                }
            }
            Err(err) => {
                core.patch(|s| {
                    s.submitting = false;
                    s.error = Some(err);
                });
            }
        });
        Ok(request_id)
    }

    pub fn stop(&self) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let run_id = if snap.has_live_snapshot {
            if !snap.running() {
                return;
            }
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap
                .runs
                .last()
                .filter(|r| r.state.is_active())
                .map(|r| r.id.clone())
            else {
                return;
            };
            id
        };
        self.core.patch(|s| s.stopping = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(&run_id, SessionControlAction::Stop) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
            core.patch(|s| s.stopping = false);
        });
    }

    /// Answers the pending approval. `decision` names it (`accept`,
    /// `acceptForSession`, `decline`, `cancel`) for machines that offer more
    /// than allow/deny.
    pub fn resolve_approval(
        &self,
        call_id: String,
        decision_id: String,
        allow: bool,
        decision: Option<String>,
    ) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_approvals {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        self.core.patch(|s| s.resolving = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            let res = port.control(
                &run_id,
                SessionControlAction::ResolveApproval {
                    call_id,
                    decision_id,
                    allow,
                    decision,
                },
            );
            match res {
                Ok(run) if !reactive => {
                    let should_poll =
                        run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                    core.upsert_run(run);
                    core.patch(|s| s.resolving = false);
                    if should_poll {
                        core.poll_until_settled(port, &run_id);
                    }
                }
                Ok(_) => core.patch(|s| s.resolving = false),
                Err(err) => {
                    core.patch(|s| {
                        s.resolving = false;
                        s.error = Some(err);
                    });
                }
            }
        });
    }

    pub fn steer(&self, text: String) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_steer || text.trim().is_empty() {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(&run_id, SessionControlAction::Steer { text }) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    pub fn answer_question(&self, request_id: String, answer: String) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_questions {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(
                &run_id,
                SessionControlAction::AnswerQuestion { request_id, answer },
            ) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    /// Answers the pending question; `rejected` declines it.
    pub fn resolve_question(
        &self,
        request_id: String,
        answers: Vec<QuestionAnswerEntry>,
        rejected: bool,
    ) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_questions {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(
                &run_id,
                SessionControlAction::ResolveQuestion {
                    request_id,
                    answers,
                    rejected,
                },
            ) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    pub fn takeover(&self) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let Some(sid) = snap
            .session_id
            .filter(|_| snap.capabilities.collaboration.takeover)
        else {
            return;
        };
        self.core.patch(|s| s.taking_over = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(&sid, SessionControlAction::Takeover) {
                Ok(updated) => {
                    core.patch(|s| {
                        s.taking_over = false;
                        if !reactive {
                            let next_owner =
                                updated.sender_id.or_else(|| s.current_user_id.clone());
                            s.owner_user_id = next_owner.clone();
                            s.owner_name = updated.sender_name.clone();
                            s.team.owner_user_id = next_owner;
                            s.team.owner_name = updated.sender_name;
                        }
                    });
                }
                Err(err) => {
                    core.patch(|s| {
                        s.taking_over = false;
                        s.error = Some(err);
                    });
                }
            }
        });
    }

    pub fn close(&self) {
        self.core.closed.store(true, Ordering::SeqCst);
        if let Some(unsub) = self.core.wake_subscription.lock().unwrap().take() {
            unsub();
        }
        self.core.current_port().close_session();
    }
}

impl Drop for UnifiedSessionController {
    fn drop(&mut self) {
        if Arc::strong_count(&self.core) <= 1 {
            self.close();
        }
    }
}
