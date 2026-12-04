//! Unified Channel 1 session controller (`UnifiedSessionController`) backed
//! strictly by `Arc<dyn AgentSessionPort>`.
//!
//! Works identically across Local (`This Computer`), Remote Host (`Other
//! Computer` over `russh`), and Cloud (`PuppyOne Cloud` over HTTP/SSE) with
//! zero machine-specific transport branches.
#![allow(dead_code)]
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, DurableRunState, InputPart, MachineCapabilities,
    ProviderCapability, SessionControlAction, SessionPortError, SessionVisibility, SubmitTurn,
    apply_run_event, project_durable_runs,
};
use crate::wake::Wake;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

/// Minimum backoff when a non-long-polling backend returns an empty poll immediately.
/// Long-polling backends (Remote Host `russh`, Local `Condvar`, Cloud SSE) return
/// immediately on live deltas or after their server timeout, adding zero extra delay.
const EMPTY_POLL_BACKOFF: Duration = Duration::from_millis(25);

/// Immutable UI snapshot projected from [`UnifiedSessionController`].
#[derive(Clone, Debug)]
pub struct UnifiedSessionState {
    pub capabilities: MachineCapabilities,
    pub session_id: Option<String>,
    pub selected_provider_id: Option<String>,
    pub runs: Vec<DurableRun>,
    pub draft: String,
    pub shared: bool,
    pub current_user_id: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_name: Option<String>,
    pub submitting: bool,
    pub loading: bool,
    pub stopping: bool,
    pub resolving: bool,
    pub taking_over: bool,
    pub error: Option<SessionPortError>,
}

impl UnifiedSessionState {
    pub fn running(&self) -> bool {
        self.runs.last().is_some_and(|r| r.state.is_active())
    }

    pub fn waiting_approval(&self) -> bool {
        self.runs
            .last()
            .is_some_and(|r| r.state == DurableRunState::WaitingApproval)
    }

    /// True only when the target machine supports collaborative takeover and
    /// another teammate currently owns the session.
    pub fn is_teammate_readonly(&self) -> bool {
        self.capabilities.collaboration.takeover
            && self
                .owner_user_id
                .as_deref()
                .zip(self.current_user_id.as_deref())
                .is_some_and(|(owner, me)| !owner.is_empty() && !me.is_empty() && owner != me)
    }

    /// Active provider descriptor from `capabilities.providers`.
    pub fn active_provider(&self) -> Option<&ProviderCapability> {
        if let Some(selected) = self.selected_provider_id.as_deref()
            && let Some(found) = self
                .capabilities
                .providers
                .iter()
                .find(|p| p.id == selected)
        {
            return Some(found);
        }
        self.capabilities.providers.first()
    }
}

struct ControllerCore {
    port: Arc<dyn AgentSessionPort>,
    state: Mutex<UnifiedSessionState>,
    cursors: Mutex<HashMap<String, u64>>,
    wake: Wake,
    closed: AtomicBool,
}

impl ControllerCore {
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
            }
            if s.owner_user_id.is_none() && run.sender_id.is_some() {
                s.owner_user_id = run.sender_id.clone();
                s.owner_name = run.sender_name.clone();
            }
            if let Some(existing) = s.runs.iter_mut().find(|r| r.id == run.id) {
                *existing = run;
            } else {
                s.runs.push(run);
            }
        });
        let mut cursors = self.cursors.lock().unwrap();
        let entry = cursors.entry(run_id).or_insert(0);
        if seq > *entry {
            *entry = seq;
        }
    }

    fn poll_until_settled(self: &Arc<Self>, run_id: &str) {
        while !self.closed.load(Ordering::SeqCst) {
            let after_seq = self
                .cursors
                .lock()
                .unwrap()
                .get(run_id)
                .copied()
                .unwrap_or(0);
            let started = Instant::now();
            let events = match self.port.poll_events(run_id, after_seq) {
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
}

/// Machine-neutral Channel 1 session controller driving Local, Remote Host, and
/// Cloud chat sessions identically through [`AgentSessionPort`].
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
            selected_provider_id,
            runs: Vec::new(),
            draft: String::new(),
            shared: false,
            current_user_id,
            owner_user_id: None,
            owner_name: None,
            submitting: false,
            loading: false,
            stopping: false,
            resolving: false,
            taking_over: false,
            error: None,
        };
        Self {
            core: Arc::new(ControllerCore {
                port,
                state: Mutex::new(state),
                cursors: Mutex::default(),
                wake,
                closed: AtomicBool::new(false),
            }),
        }
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        self.core.state.lock().unwrap().capabilities.clone()
    }

    pub fn snapshot(&self) -> UnifiedSessionState {
        self.core.state.lock().unwrap().clone()
    }

    pub fn projection(&self) -> AgentProjection {
        let state = self.core.state.lock().unwrap();
        project_durable_runs(&state.runs, state.current_user_id.as_deref())
    }

    pub fn can_release(&self) -> bool {
        !self.core.state.lock().unwrap().submitting
    }

    pub fn set_draft(&self, draft: String) {
        self.core.patch(|s| s.draft = draft);
    }

    pub fn set_provider(&self, provider_id: Option<String>) {
        self.core.patch(|s| s.selected_provider_id = provider_id);
    }

    pub fn set_shared(&self, shared: bool) {
        let (allowed, session_id) = {
            let state = self.core.state.lock().unwrap();
            (
                state.capabilities.collaboration.team_visibility,
                state.session_id.clone(),
            )
        };
        if !allowed {
            return;
        }
        self.core.patch(|s| s.shared = shared);
        let Some(sid) = session_id else {
            return;
        };
        let core = self.core.clone();
        let visibility = if shared {
            SessionVisibility::Project
        } else {
            SessionVisibility::Private
        };
        std::thread::spawn(move || {
            if let Err(err) = core
                .port
                .control(&sid, SessionControlAction::SetVisibility { visibility })
            {
                core.patch(|s| s.error = Some(err));
            }
        });
    }

    /// Loads durable runs for the bound `session_id` and resumes cursor
    /// streaming if the latest run is still active.
    pub fn hydrate(&self) {
        let Some(session_id) = self.core.state.lock().unwrap().session_id.clone() else {
            return;
        };
        self.core.patch(|s| {
            s.loading = true;
            s.error = None;
        });
        let core = self.core.clone();
        std::thread::spawn(move || match core.port.get_runs(&session_id) {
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
                    s.runs = runs;
                    if let Some(first) = s.runs.first() {
                        s.shared = first.visibility == SessionVisibility::Project;
                        if s.owner_user_id.is_none() {
                            s.owner_user_id = first.sender_id.clone();
                            s.owner_name = first.sender_name.clone();
                        }
                    }
                });
                if let Some(run_id) = resume_run {
                    core.poll_until_settled(&run_id);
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
        let turn = {
            let state = self.core.state.lock().unwrap();
            let visibility = state.capabilities.collaboration.team_visibility.then(|| {
                if state.shared {
                    SessionVisibility::Project
                } else {
                    SessionVisibility::Private
                }
            });
            let turn = SubmitTurn {
                request_id: uuid::Uuid::new_v4().to_string(),
                session_id: state.session_id.clone(),
                provider_id: state.selected_provider_id.clone(),
                model_id: None,
                mode_id: None,
                visibility,
                parts,
            };
            turn.validate_for(&state.capabilities)?;
            turn
        };
        let request_id = turn.request_id.clone();
        self.core.patch(|s| {
            s.submitting = true;
            s.draft.clear();
            s.error = None;
        });
        let core = self.core.clone();
        std::thread::spawn(move || match core.port.submit(turn) {
            Ok(run) => {
                let run_id = run.id.clone();
                let should_poll =
                    run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                core.upsert_run(run);
                core.patch(|s| s.submitting = false);
                if should_poll {
                    core.poll_until_settled(&run_id);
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
        let Some(run_id) = self
            .core
            .state
            .lock()
            .unwrap()
            .runs
            .last()
            .filter(|r| r.state.is_active())
            .map(|r| r.id.clone())
        else {
            return;
        };
        self.core.patch(|s| s.stopping = true);
        let core = self.core.clone();
        std::thread::spawn(move || {
            match core.port.control(&run_id, SessionControlAction::Stop) {
                Ok(run) => core.upsert_run(run),
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
            core.patch(|s| s.stopping = false);
        });
    }

    pub fn resolve_approval(&self, call_id: String, decision_id: String, allow: bool) {
        let (supported, run_id) = {
            let state = self.core.state.lock().unwrap();
            (
                state.capabilities.supports_approvals,
                state.runs.last().map(|r| r.id.clone()),
            )
        };
        let Some(run_id) = run_id.filter(|_| supported) else {
            return;
        };
        self.core.patch(|s| s.resolving = true);
        let core = self.core.clone();
        std::thread::spawn(move || {
            let res = core.port.control(
                &run_id,
                SessionControlAction::ResolveApproval {
                    call_id,
                    decision_id,
                    allow,
                },
            );
            match res {
                Ok(run) => {
                    let should_poll =
                        run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                    core.upsert_run(run);
                    core.patch(|s| s.resolving = false);
                    if should_poll {
                        core.poll_until_settled(&run_id);
                    }
                }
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
        let (supported, run_id) = {
            let state = self.core.state.lock().unwrap();
            (
                state.capabilities.supports_steer,
                state.runs.last().map(|r| r.id.clone()),
            )
        };
        let Some(run_id) = run_id.filter(|_| supported && !text.trim().is_empty()) else {
            return;
        };
        let core = self.core.clone();
        std::thread::spawn(move || {
            match core
                .port
                .control(&run_id, SessionControlAction::Steer { text })
            {
                Ok(run) => core.upsert_run(run),
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    pub fn answer_question(&self, request_id: String, answer: String) {
        let (supported, run_id) = {
            let state = self.core.state.lock().unwrap();
            (
                state.capabilities.supports_questions,
                state.runs.last().map(|r| r.id.clone()),
            )
        };
        let Some(run_id) = run_id.filter(|_| supported) else {
            return;
        };
        let core = self.core.clone();
        std::thread::spawn(move || {
            match core.port.control(
                &run_id,
                SessionControlAction::AnswerQuestion { request_id, answer },
            ) {
                Ok(run) => core.upsert_run(run),
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    pub fn takeover(&self) {
        let (supported, session_id) = {
            let state = self.core.state.lock().unwrap();
            (
                state.capabilities.collaboration.takeover,
                state.session_id.clone(),
            )
        };
        let Some(sid) = session_id.filter(|_| supported) else {
            return;
        };
        self.core.patch(|s| s.taking_over = true);
        let core = self.core.clone();
        std::thread::spawn(move || {
            match core.port.control(&sid, SessionControlAction::Takeover) {
                Ok(updated) => {
                    core.patch(|s| {
                        s.taking_over = false;
                        s.owner_user_id = updated.sender_id.or_else(|| s.current_user_id.clone());
                        s.owner_name = updated.sender_name;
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
    }
}

impl Drop for UnifiedSessionController {
    fn drop(&mut self) {
        if Arc::strong_count(&self.core) <= 1 {
            self.core.closed.store(true, Ordering::SeqCst);
        }
    }
}
