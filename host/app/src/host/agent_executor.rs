//! Composition-root implementation of `po-workspace`'s [`HostAgentExecutor`]
//! backed by `po-agent`'s real [`AgentHostHandle`].
//!
//! Keeps the crate DAG strictly downward (the Host program composes the
//! engine, the products and `po-workspace`; `po-workspace` never depends on
//! `po-agent`).
//!
//! Security boundary:
//! - Every turn execution requires an authoritative `folder_root` resolved by
//!   `HostSsh` from the host's local `Folders` registry after checking
//!   `Capability::Agent`. Missing or non-directory roots are refused with
//!   `PermissionDenied`.
//! - Only canonicalized granted folder roots are authorized on the host's
//!   internal `AgentHostHandle`.
use crate::agent::contract::dto::{
    AgentProjection, DraftReference, OperationFailure, RuntimeInspection, SessionFrame,
    SessionOpenResult, SessionSnapshot,
};
use crate::agent::contract::protocol::{
    AgentEvent, AgentRequest, AgentResponse, ApprovalDecision, CreateSession, FeedAck,
    InterruptTurn, ListSessions, OpenSession, ResolveApproval, ResolveQuestion, ResumeSession,
    RuntimeQuery, SessionTarget, StageFile, StageReferences, StartTurn,
};
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, DurableToolCall, IncrementalRunProjector, IncrementalStep,
    ProviderCapability, SessionPortError, SessionPortErrorCode, SessionSummary, SubmitTurn,
};
use po_providers::{AgentHostHandle, AgentHostOptions, start_production_host};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionMode, HostExecutionOutput, HostRunSink,
    is_home_directory,
};
use crate::workspace::hosts::remote::runtime;
use base64::Engine as _;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

/// Virtual window ID used by the Window process's Channel 1 remote proxy when
/// operating on `po-agent`'s single `AgentHostHandle`.
pub const HOST_VIRTUAL_WINDOW_ID: u64 = 0x504f_484f_5354;

/// Abstract host-side runtime driver seam separating [`RuntimeHostAgentExecutor`]'s
/// folder-grant enforcement from [`AgentHostHandle`]'s live process runtime (enabling
/// deterministic tests over real `russh` without spawning external CLIs).
pub trait HostRuntimeDriver: Send + Sync {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError>;
    fn run_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
    ) -> Result<HostExecutionOutput, SessionPortError>;
    fn resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError>;

    /// Non-blocking streaming turn submission. Default implementation bridges
    /// synchronous test mocks into `sink`.
    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let outcome = self.run_turn(root_path, ctx);
        sink.complete_with_output(outcome);
        Ok(HostExecutionMode::Completed)
    }

    /// Non-blocking streaming approval resolution. Default implementation
    /// bridges synchronous test mocks into `sink`.
    fn start_resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        if let Some(out) = self.resolve_approval(root_path, run_id, call_id, allow)? {
            sink.complete_with_output(Ok(out));
        }
        Ok(HostExecutionMode::Completed)
    }

    fn stop_run(&self, root_path: &Path, run_id: &str) -> Result<(), SessionPortError>;

    fn list_sessions(
        &self,
        _root_path: &Path,
        _limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        Ok(None)
    }

    fn get_runs(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        Ok(None)
    }

    fn prepare_session(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        Ok(None)
    }

    fn start_resolve_question(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _request_id: &str,
        _answers: Vec<Vec<String>>,
        _sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        Ok(HostExecutionMode::Completed)
    }
}

/// Host-side Channel 1 [`HostAgentExecutor`] wired at the composition root.
///
/// Enforces that every turn carries a host-resolved `folder_root` backed by an
/// existing directory before invoking [`HostRuntimeDriver`].
pub struct RuntimeHostAgentExecutor {
    driver: Arc<dyn HostRuntimeDriver>,
    run_roots: Mutex<HashMap<String, PathBuf>>,
}

impl RuntimeHostAgentExecutor {
    pub fn new(driver: Arc<dyn HostRuntimeDriver>) -> Self {
        Self {
            driver,
            run_roots: Mutex::default(),
        }
    }

    fn validate_root(root: Option<&Path>) -> Result<PathBuf, SessionPortError> {
        let Some(root) = root else {
            return Err(SessionPortError::permission_denied(
                "Folder is not shared or lacks folder.agent capability.",
            ));
        };
        let canonical = crate::platform::paths::canonical_user_path(root).map_err(|_| {
            SessionPortError::permission_denied("Shared folder root is unavailable on this host.")
        })?;
        if !canonical.is_dir() {
            return Err(SessionPortError::permission_denied(
                "Shared folder root is not a directory.",
            ));
        }
        if is_home_directory(&canonical) {
            return Err(SessionPortError::permission_denied(
                "Home directory sessions are not available remotely.",
            ));
        }
        Ok(canonical)
    }

    fn validate_and_record_root(
        &self,
        ctx: &HostExecutionContext,
    ) -> Result<PathBuf, SessionPortError> {
        let canonical = Self::validate_root(ctx.folder_root.as_deref())?;
        self.run_roots
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), canonical.clone());
        Ok(canonical)
    }
}

impl HostAgentExecutor for RuntimeHostAgentExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        self.driver.discover_providers().unwrap_or_default()
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.run_turn(&canonical, &ctx)
    }

    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.start_turn(&canonical, &ctx, sink)
    }

    fn resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active host run not found for approval resolution.",
            ));
        };
        self.driver.resolve_approval(&root, run_id, call_id, allow)
    }

    fn start_resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active host run not found for approval resolution.",
            ));
        };
        self.driver
            .start_resolve_approval(&root, run_id, call_id, allow, sink)
    }

    fn stop(&self, _folder_id: &str, run_id: &str) -> Result<(), SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Ok(());
        };
        self.driver.stop_run(&root, run_id)
    }

    fn list_sessions(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let canonical = Self::validate_root(folder_root)?;
        self.driver.list_sessions(&canonical, limit)
    }

    fn get_runs(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        let canonical = Self::validate_root(folder_root)?;
        let runs = self.driver.get_runs(&canonical, folder_id, session_id)?;
        if let Some(runs) = &runs {
            let mut roots = self.run_roots.lock().unwrap();
            for run in runs {
                roots.insert(run.id.clone(), canonical.clone());
            }
        }
        Ok(runs)
    }

    fn prepare_session(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        let canonical = Self::validate_root(folder_root)?;
        self.driver.prepare_session(&canonical, folder_id, turn)
    }

    fn start_resolve_question(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let root = match self.run_roots.lock().unwrap().get(run_id).cloned() {
            Some(root) => root,
            None => Self::validate_root(folder_root)?,
        };
        self.driver
            .start_resolve_question(&root, run_id, request_id, answers, sink)
    }
}

/// Control callbacks used by [`SessionFrameDispatcher`] to acknowledge applied
/// `SessionFrame::Delta` frames and perform ONE-SHOT `ResumeSession` recovery
/// strictly when `ResyncRequired` / revision gaps / malformed frames occur.
pub trait FeedControl: Send + Sync {
    fn acknowledge_feed(&self, ack: FeedAck);
    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError>;
}

struct ActiveStreamRun {
    run_id: String,
    projector: IncrementalRunProjector,
    sink: HostRunSink,
}

struct AttachedSessionState {
    root_path: String,
    agent_session_id: String,
    instance_id: Option<String>,
    subscription_id: String,
    stream_id: String,
    revision: i64,
    projection: AgentProjection,
    active_run: Option<ActiveStreamRun>,
}

/// Event-driven live replica applying `po-agent` `SessionFrame::Delta` patches
/// in-memory via [`AgentProjection::apply`] and projecting exact incremental
/// Channel 1 events straight into [`HostRunSink`] with **zero `ResumeSession`
/// polling** on the normal streaming path.
#[derive(Default)]
pub struct SessionFrameDispatcher {
    subscriptions: Mutex<HashMap<String, AttachedSessionState>>,
}

impl SessionFrameDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an attached `po-agent` subscription from its baseline
    /// [`SessionSnapshot`] returned by `AttachSession`.
    pub fn register_subscription(
        &self,
        root_path: String,
        agent_session_id: String,
        instance_id: Option<String>,
        subscription_id: String,
        snapshot: &SessionSnapshot,
    ) -> Result<(), SessionPortError> {
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Host Agent session snapshot failed projection: {err}"
            ))
        })?;
        let state = AttachedSessionState {
            root_path,
            agent_session_id,
            instance_id: snapshot.session.instance_id.clone().or(instance_id),
            subscription_id: subscription_id.clone(),
            stream_id: snapshot.cursor.stream_id.clone(),
            revision: snapshot.cursor.revision,
            projection,
            active_run: None,
        };
        self.subscriptions
            .lock()
            .unwrap()
            .insert(subscription_id, state);
        Ok(())
    }

    /// Attaches a new streaming [`HostRunSink`] to `subscription_id` BEFORE
    /// `StartTurn` is sent so even immediate `SessionFrame::Delta` events are
    /// captured with zero race window.
    pub fn begin_run(
        &self,
        subscription_id: &str,
        run_id: String,
        sink: HostRunSink,
    ) -> Result<(), SessionPortError> {
        let mut subs = self.subscriptions.lock().unwrap();
        let Some(state) = subs.get_mut(subscription_id) else {
            return Err(SessionPortError::unavailable(
                "Host Agent session feed is not attached.",
            ));
        };
        let projector = IncrementalRunProjector::for_next_turn(&state.projection);
        state.active_run = Some(ActiveStreamRun {
            run_id,
            projector,
            sink,
        });
        Ok(())
    }

    /// Binds `StartTurn`'s returned `turn_id` to the active run and observes the
    /// latest projection immediately in case early frames raced ahead of the receipt.
    pub fn bind_turn_id(&self, subscription_id: &str, run_id: &str, turn_id: String) {
        let emission = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else {
                return;
            };
            if let Some(active) = state.active_run.as_mut()
                && active.run_id == run_id
            {
                active.projector.set_turn_id(turn_id);
            }
            observe_active_run(state)
        };
        if let Some((sink, step)) = emission {
            flush_step(&sink, step);
        }
    }

    /// Re-attaches `sink` onto the active run after `ResolveApproval` while
    /// preserving the projector's `emitted_text_bytes` and `emitted_tools`
    /// cursors so already-streamed content is never duplicated.
    pub fn resume_after_approval(
        &self,
        subscription_id: &str,
        run_id: &str,
        turn_id: &str,
        sink: HostRunSink,
    ) {
        let mut subs = self.subscriptions.lock().unwrap();
        let Some(state) = subs.get_mut(subscription_id) else {
            return;
        };
        if let Some(active) = state.active_run.as_mut()
            && active.run_id == run_id
        {
            active.sink = sink;
            if !turn_id.is_empty() {
                active.projector.set_turn_id(turn_id.to_owned());
            }
        } else {
            state.active_run = Some(ActiveStreamRun {
                run_id: run_id.to_owned(),
                projector: IncrementalRunProjector::new(
                    (!turn_id.is_empty()).then(|| turn_id.to_owned()),
                ),
                sink,
            });
        }
    }

    /// Detaches an active run (e.g. on `Stop` or `StartTurn` failure).
    pub fn clear_run(&self, subscription_id: &str, run_id: &str) {
        let mut subs = self.subscriptions.lock().unwrap();
        if let Some(state) = subs.get_mut(subscription_id)
            && state
                .active_run
                .as_ref()
                .is_some_and(|active| active.run_id == run_id)
        {
            state.active_run = None;
        }
    }

    /// Handles one inbound `po-agent` [`SessionFrame`] in strict FIFO order.
    pub fn handle_frame(&self, frame: SessionFrame, control: &dyn FeedControl) {
        match frame {
            SessionFrame::Delta {
                subscription_id,
                stream_id,
                base_revision,
                revision,
                display_patch,
                session,
                ..
            } => {
                enum DeltaDecision {
                    Ignore,
                    Applied {
                        ack: FeedAck,
                        emission: Option<(HostRunSink, IncrementalStep)>,
                    },
                    NeedsResync {
                        root_path: String,
                        agent_session_id: String,
                    },
                }

                let decision = {
                    let mut subs = self.subscriptions.lock().unwrap();
                    let Some(state) = subs.get_mut(&subscription_id) else {
                        return;
                    };
                    if revision <= state.revision {
                        DeltaDecision::Ignore
                    } else if stream_id == state.stream_id
                        && base_revision == state.revision
                        && session.id == state.agent_session_id
                    {
                        match state.projection.apply(&display_patch) {
                            Ok(next_projection) => {
                                state.projection = next_projection;
                                state.revision = revision;
                                if let Some(inst) = session.instance_id.clone() {
                                    state.instance_id = Some(inst);
                                }
                                let emission = observe_active_run(state);
                                let ack = FeedAck {
                                    root_path: state.root_path.clone(),
                                    session_id: state.agent_session_id.clone(),
                                    instance_id: state.instance_id.clone(),
                                    subscription_id: state.subscription_id.clone(),
                                    stream_id: state.stream_id.clone(),
                                    revision: state.revision,
                                };
                                DeltaDecision::Applied { ack, emission }
                            }
                            Err(_) => DeltaDecision::NeedsResync {
                                root_path: state.root_path.clone(),
                                agent_session_id: state.agent_session_id.clone(),
                            },
                        }
                    } else {
                        DeltaDecision::NeedsResync {
                            root_path: state.root_path.clone(),
                            agent_session_id: state.agent_session_id.clone(),
                        }
                    }
                };

                match decision {
                    DeltaDecision::Ignore => {}
                    DeltaDecision::Applied { ack, emission } => {
                        if let Some((sink, step)) = emission {
                            flush_step(&sink, step);
                        }
                        control.acknowledge_feed(ack);
                    }
                    DeltaDecision::NeedsResync {
                        root_path,
                        agent_session_id,
                    } => {
                        self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                    }
                }
            }
            SessionFrame::ResyncRequired {
                subscription_id, ..
            }
            | SessionFrame::Malformed {
                subscription_id: Some(subscription_id),
                ..
            } => {
                let target = {
                    let subs = self.subscriptions.lock().unwrap();
                    subs.get(&subscription_id)
                        .map(|s| (s.root_path.clone(), s.agent_session_id.clone()))
                };
                if let Some((root_path, agent_session_id)) = target {
                    self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                }
            }
            SessionFrame::Malformed {
                subscription_id: None,
                ..
            } => {}
        }
    }

    fn resync_once(
        &self,
        subscription_id: &str,
        root_path: &str,
        agent_session_id: &str,
        control: &dyn FeedControl,
    ) {
        let Ok(snapshot) = control.resync_once(root_path, agent_session_id) else {
            return;
        };
        let Ok(next_projection) = AgentProjection::project(&snapshot.display, None) else {
            return;
        };
        let (ack, emission) = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else {
                return;
            };
            state.stream_id = snapshot.cursor.stream_id.clone();
            state.revision = snapshot.cursor.revision;
            state.projection = next_projection;
            if let Some(inst) = snapshot.session.instance_id.clone() {
                state.instance_id = Some(inst);
            }
            let emission = observe_active_run(state);
            let ack = FeedAck {
                root_path: state.root_path.clone(),
                session_id: state.agent_session_id.clone(),
                instance_id: state.instance_id.clone(),
                subscription_id: state.subscription_id.clone(),
                stream_id: state.stream_id.clone(),
                revision: state.revision,
            };
            (ack, emission)
        };
        if let Some((sink, step)) = emission {
            flush_step(&sink, step);
        }
        control.acknowledge_feed(ack);
    }
}

fn observe_active_run(state: &mut AttachedSessionState) -> Option<(HostRunSink, IncrementalStep)> {
    let active = state.active_run.as_mut()?;
    if active.sink.is_terminal() {
        state.active_run = None;
        return None;
    }
    let step = active.projector.observe(&state.projection);
    let sink = active.sink.clone();
    if step.terminal.is_some() {
        state.active_run = None;
    }
    if step.events.is_empty() && step.terminal.is_none() {
        return None;
    }
    Some((sink, step))
}

fn flush_step(sink: &HostRunSink, step: IncrementalStep) {
    for event in step.events {
        sink.emit(event);
    }
    if let Some(final_state) = step.terminal {
        let err_code =
            (final_state == DurableRunState::Failed).then(|| "host_runtime_failed".into());
        sink.finish(final_state, err_code);
    }
}

#[derive(Clone, Debug)]
struct BoundSession {
    root_path: String,
    agent_session_id: String,
    subscription_id: String,
}

#[derive(Clone, Debug)]
struct BoundRun {
    root_path: String,
    agent_session_id: String,
    subscription_id: String,
    turn_id: String,
}

struct HandleFeedControl {
    handle: AgentHostHandle,
}

impl FeedControl for HandleFeedControl {
    fn acknowledge_feed(&self, ack: FeedAck) {
        let _ = runtime().block_on(
            self.handle
                .request(HOST_VIRTUAL_WINDOW_ID, AgentRequest::AcknowledgeFeed(ack)),
        );
    }

    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError> {
        let resp = runtime()
            .block_on(self.handle.request(
                HOST_VIRTUAL_WINDOW_ID,
                AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_path.to_owned(),
                    session_id: Some(session_id.to_owned()),
                    ..ResumeSession::default()
                }),
            ))
            .map_err(engine_failure)?;
        match resp {
            AgentResponse::Snapshot(snapshot) => Ok(snapshot),
            _ => Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected resync response.",
            )),
        }
    }
}

/// Production [`HostRuntimeDriver`] lazily starting `po-agent`'s real
/// [`AgentHostHandle`] inside `--puppyone-host` and streaming incremental
/// `SessionFrame::Delta` patches directly into [`HostRunSink`] with zero
/// `ResumeSession` polling.
pub struct AgentHostRuntimeDriver {
    user_data_path: PathBuf,
    app_version: String,
    handle: OnceLock<Result<AgentHostHandle, String>>,
    managed_guest_roots: bool,
    authorized_roots: Mutex<HashSet<String>>,
    sessions: Mutex<HashMap<(String, String), BoundSession>>,
    runs: Mutex<HashMap<String, BoundRun>>,
    dispatcher: Arc<SessionFrameDispatcher>,
}

impl AgentHostRuntimeDriver {
    #[allow(dead_code)]
    pub fn new(user_data_path: PathBuf, app_version: String) -> Self {
        Self {
            user_data_path,
            app_version,
            handle: OnceLock::new(),
            managed_guest_roots: false,
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            runs: Mutex::default(),
            dispatcher: Arc::new(SessionFrameDispatcher::new()),
        }
    }

    /// Creates a driver attached to the Window process's existing
    /// [`AgentHostHandle`] without starting a second Agent runtime (Phase 1).
    /// Root authorization is owned strictly by `SharedAgentScope` via
    /// `AgentHostHandle::configure_remote_guest`.
    pub fn with_handle(handle: AgentHostHandle) -> Self {
        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        Self::attach_virtual_window(&handle, &dispatcher);
        let cell = OnceLock::new();
        let _ = cell.set(Ok(handle));
        Self {
            user_data_path: PathBuf::new(),
            app_version: String::new(),
            handle: cell,
            managed_guest_roots: true,
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            runs: Mutex::default(),
            dispatcher,
        }
    }

    fn attach_virtual_window(handle: &AgentHostHandle, dispatcher: &Arc<SessionFrameDispatcher>) {
        let (tx, rx) = mpsc::channel::<SessionFrame>();
        let dispatcher = dispatcher.clone();
        let control = HandleFeedControl {
            handle: handle.clone(),
        };
        let _ = std::thread::Builder::new()
            .name("puppyone-host-stream-dispatcher".into())
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    dispatcher.handle_frame(frame, &control);
                }
            });
        handle.open_window(
            HOST_VIRTUAL_WINDOW_ID,
            Box::new(move |event: AgentEvent| {
                let AgentEvent::SessionFrame(frame) = event;
                let _ = tx.send(frame);
            }),
        );
    }

    fn handle(&self) -> Result<AgentHostHandle, SessionPortError> {
        let result = self.handle.get_or_init(|| {
            let options = AgentHostOptions {
                user_data_path: self.user_data_path.clone(),
                app_version: self.app_version.clone(),
                executable_path: std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
                ..AgentHostOptions::default()
            };
            let handle = start_production_host(options).map_err(|e| e.to_string())?;
            Self::attach_virtual_window(&handle, &self.dispatcher);
            Ok(handle)
        });
        match result {
            Ok(handle) => Ok(handle.clone()),
            Err(err) => Err(SessionPortError::unavailable(format!(
                "Unable to start host Agent runtime: {err}"
            ))),
        }
    }

    fn request(&self, req: AgentRequest) -> Result<AgentResponse, SessionPortError> {
        let handle = self.handle()?;
        let reply = runtime().block_on(handle.request(HOST_VIRTUAL_WINDOW_ID, req));
        reply.map_err(engine_failure)
    }

    fn ensure_root_authorized(&self, root_path: &Path) -> Result<String, SessionPortError> {
        let root_str = root_path.to_string_lossy().into_owned();
        if self.managed_guest_roots {
            return Ok(root_str);
        }
        let handle = self.handle()?;
        let mut set = self.authorized_roots.lock().unwrap();
        if set.insert(root_str.clone()) {
            handle.authorize_roots(HOST_VIRTUAL_WINDOW_ID, set.iter().cloned());
        }
        Ok(root_str)
    }

    fn bind_snapshot(
        &self,
        folder_id: &str,
        host_session_id: &str,
        root_str: &str,
        snapshot: Box<SessionSnapshot>,
    ) -> Result<BoundSession, SessionPortError> {
        let agent_session_id = snapshot.session.id.clone();
        let instance_id = snapshot.session.instance_id.clone();
        let attach_resp = self.request(AgentRequest::AttachSession(SessionTarget {
            root_path: root_str.to_owned(),
            session_id: agent_session_id.clone(),
            instance_id: instance_id.clone(),
        }))?;
        let AgentResponse::FeedReceipt(receipt) = attach_resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected attach-session response.",
            ));
        };
        let baseline = receipt.snapshot.unwrap_or(snapshot);
        let subscription_id = receipt.subscription_id;
        self.dispatcher.register_subscription(
            root_str.to_owned(),
            agent_session_id.clone(),
            instance_id,
            subscription_id.clone(),
            &baseline,
        )?;
        let bound = BoundSession {
            root_path: root_str.to_owned(),
            agent_session_id: agent_session_id.clone(),
            subscription_id,
        };
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(
            (folder_id.to_owned(), host_session_id.to_owned()),
            bound.clone(),
        );
        sessions.insert((folder_id.to_owned(), agent_session_id), bound.clone());
        Ok(bound)
    }

    /// The runtime of `session_id` as this computer lists it (recorded
    /// conversations and the archived catalog); opening needs it.
    fn listed_runtime(&self, root_str: &str, session_id: &str) -> Option<String> {
        let Ok(AgentResponse::Sessions(page)) =
            self.request(AgentRequest::ListSessions(ListSessions {
                root_path: root_str.to_owned(),
                include_archived: Some(true),
                ..ListSessions::default()
            }))
        else {
            return None;
        };
        page.sessions
            .into_iter()
            .find(|item| item.id == session_id)
            .and_then(|item| {
                item.runtime_id
                    .filter(|id| !id.trim().is_empty())
                    .or_else(|| (!item.provider.trim().is_empty()).then_some(item.provider))
            })
    }

    fn ensure_session(
        &self,
        folder_id: &str,
        host_session_id: &str,
        root_str: &str,
        ctx: &HostExecutionContext,
    ) -> Result<BoundSession, SessionPortError> {
        let key = (folder_id.to_owned(), host_session_id.to_owned());
        if let Some(existing) = self.sessions.lock().unwrap().get(&key).cloned() {
            return Ok(existing);
        }
        // If `host_session_id` names an existing live or historical session on
        // this machine, attach directly to it instead of spawning a duplicate.
        if !host_session_id.trim().is_empty()
            && !host_session_id.starts_with("host-session-")
            && let Ok(AgentResponse::Snapshot(resumed)) =
                self.request(AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_str.to_owned(),
                    session_id: Some(host_session_id.to_owned()),
                    ..ResumeSession::default()
                }))
        {
            return self.bind_snapshot(folder_id, host_session_id, root_str, resumed);
        }
        let resp = self.request(AgentRequest::CreateSession(CreateSession {
            root_path: root_str.to_owned(),
            runtime_id: ctx.turn.provider_id.clone(),
            model: ctx.turn.model_id.clone(),
            mode: ctx.turn.mode_id.clone(),
            ..CreateSession::default()
        }))?;
        let AgentResponse::Snapshot(created_snapshot) = resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected create-session response.",
            ));
        };
        self.bind_snapshot(folder_id, host_session_id, root_str, created_snapshot)
    }

    fn stage_inline_images(
        &self,
        root_str: &str,
        ctx: &HostExecutionContext,
    ) -> Result<(Option<String>, Option<Vec<DraftReference>>), SessionPortError> {
        let images = ctx.turn.image_attachments();
        if images.is_empty() {
            return Ok((None, None));
        }
        let mut files = Vec::with_capacity(images.len());
        for img in images {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(img.data_base64.trim())
                .map_err(|_| {
                    SessionPortError::invalid_input("Invalid base64 image attachment payload.")
                })?;
            files.push(StageFile {
                name: img.name.clone(),
                mime: img.mime_type.clone(),
                size: bytes.len() as f64,
                path: None,
                bytes: Some(Arc::new(bytes)),
            });
        }
        let epoch = format!("host-{}", ctx.run_id);
        let resp = self.request(AgentRequest::StageReferences(StageReferences {
            root_path: root_str.to_owned(),
            epoch: epoch.clone(),
            files,
        }))?;
        match resp {
            AgentResponse::References(refs) => Ok((Some(epoch), Some(refs))),
            _ => Ok((None, None)),
        }
    }
}

impl HostRuntimeDriver for AgentHostRuntimeDriver {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        let resp = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery::default()))?;
        let AgentResponse::Inspection(inspection) = resp else {
            return Ok(Vec::new());
        };
        Ok(providers_from_inspection(&inspection, |id| {
            let own = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery {
                runtime_id: Some(id.to_owned()),
                ..RuntimeQuery::default()
            }));
            match own {
                Ok(AgentResponse::Inspection(own)) => Some(*own),
                _ => None,
            }
        }))
    }

    fn run_turn(
        &self,
        _root_path: &Path,
        _ctx: &HostExecutionContext,
    ) -> Result<HostExecutionOutput, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentHostRuntimeDriver uses non-blocking start_turn streaming.",
        ))
    }

    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let bound = self.ensure_session(&ctx.folder_id, &ctx.session_id, &root_str, ctx)?;
        let (reference_epoch, references) = self.stage_inline_images(&root_str, ctx)?;
        let prompt = ctx.turn.prompt_text();
        let prompt = if prompt.trim().is_empty() && references.is_some() {
            "Inspect the attached image(s).".into()
        } else {
            prompt
        };

        // Attach streaming sink BEFORE sending StartTurn so immediate deltas
        // cannot outrace registration.
        self.dispatcher
            .begin_run(&bound.subscription_id, ctx.run_id.clone(), sink)?;

        let resp = match self.request(AgentRequest::StartTurn(StartTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            command_id: Some(ctx.turn.request_id.clone()),
            prompt,
            model: ctx.turn.model_id.clone(),
            mode: ctx.turn.mode_id.clone(),
            reference_epoch,
            references,
            ..StartTurn::default()
        })) {
            Ok(resp) => resp,
            Err(err) => {
                self.dispatcher
                    .clear_run(&bound.subscription_id, &ctx.run_id);
                return Err(err);
            }
        };

        if let AgentResponse::Receipt(receipt) = resp
            && let Some(tid) = receipt.turn_id
        {
            self.runs.lock().unwrap().insert(
                ctx.run_id.clone(),
                BoundRun {
                    root_path: bound.root_path.clone(),
                    agent_session_id: bound.agent_session_id.clone(),
                    subscription_id: bound.subscription_id.clone(),
                    turn_id: tid.clone(),
                },
            );
            self.dispatcher
                .bind_turn_id(&bound.subscription_id, &ctx.run_id, tid);
        }
        Ok(HostExecutionMode::Streaming)
    }

    fn resolve_approval(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _call_id: &str,
        _allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentHostRuntimeDriver uses non-blocking start_resolve_approval streaming.",
        ))
    }

    fn start_resolve_approval(
        &self,
        _root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(bound) = self.runs.lock().unwrap().get(run_id).cloned() else {
            return Ok(HostExecutionMode::Completed);
        };
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        let decision = if allow {
            ApprovalDecision::Accept
        } else {
            ApprovalDecision::Decline
        };
        self.request(AgentRequest::ResolveApproval(ResolveApproval {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: call_id.to_owned(),
            command_id: None,
            preconditions: Default::default(),
            decision,
        }))?;
        Ok(HostExecutionMode::Streaming)
    }

    fn stop_run(&self, _root_path: &Path, run_id: &str) -> Result<(), SessionPortError> {
        let Some(bound) = self.runs.lock().unwrap().get(run_id).cloned() else {
            return Ok(());
        };
        self.dispatcher.clear_run(&bound.subscription_id, run_id);
        let _ = self.request(AgentRequest::InterruptTurn(InterruptTurn {
            root_path: bound.root_path,
            session_id: bound.agent_session_id,
            turn_id: bound.turn_id,
            command_id: None,
            preconditions: Default::default(),
        }))?;
        Ok(())
    }

    fn list_sessions(
        &self,
        root_path: &Path,
        limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let resp = self.request(AgentRequest::ListSessions(ListSessions {
            root_path: root_str,
            include_archived: Some(false),
            limit: (limit > 0).then_some(limit as i64),
            ..ListSessions::default()
        }))?;
        let AgentResponse::Sessions(page) = resp else {
            return Ok(Some(Vec::new()));
        };
        let summaries = page
            .sessions
            .into_iter()
            .map(|item| SessionSummary {
                id: item.id,
                title: (!item.title.trim().is_empty()).then_some(item.title),
                provider_id: item
                    .runtime_id
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| (!item.provider.trim().is_empty()).then_some(item.provider)),
                updated_at: item.updated_at,
                ..SessionSummary::default()
            })
            .collect();
        Ok(Some(summaries))
    }

    fn prepare_session(
        &self,
        root_path: &Path,
        folder_id: &str,
        turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let resp = self.request(AgentRequest::CreateSession(CreateSession {
            root_path: root_str.clone(),
            runtime_id: turn.provider_id.clone(),
            model: turn.model_id.clone(),
            mode: turn.mode_id.clone(),
            ..CreateSession::default()
        }))?;
        let AgentResponse::Snapshot(created_snapshot) = resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected create-session response.",
            ));
        };
        let real_id = created_snapshot.session.id.clone();
        self.bind_snapshot(folder_id, &real_id, &root_str, created_snapshot)?;
        Ok(Some(real_id))
    }

    fn get_runs(
        &self,
        root_path: &Path,
        folder_id: &str,
        session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        // Reading a conversation never starts its CLI here: open it (a recorded
        // one comes straight from this computer's `chats.sqlite`). Resume only
        // when it cannot be opened, as before records existed.
        let opened = self
            .listed_runtime(&root_str, session_id)
            .map(|runtime_id| {
                self.request(AgentRequest::OpenSession(OpenSession {
                    root_path: root_str.clone(),
                    session_id: session_id.to_owned(),
                    runtime_id,
                    item_id: None,
                }))
            });
        let snapshot = match opened {
            Some(Ok(AgentResponse::Opened(SessionOpenResult::Opened(snapshot)))) => snapshot,
            _ => {
                let resp = self.request(AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_str.clone(),
                    session_id: Some(session_id.to_owned()),
                    ..ResumeSession::default()
                }))?;
                match resp {
                    AgentResponse::Snapshot(snapshot) => snapshot,
                    AgentResponse::NoSnapshot => return Ok(Some(Vec::new())),
                    _ => {
                        return Err(SessionPortError::unavailable(
                            "Host Agent runtime returned unexpected resume-session response.",
                        ));
                    }
                }
            }
        };
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Host Agent session snapshot failed projection: {err}"
            ))
        })?;
        let provider_id = snapshot
            .session
            .runtime_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                (!snapshot.session.provider.trim().is_empty())
                    .then(|| snapshot.session.provider.clone())
            });
        let real_session_id = snapshot.session.id.clone();
        let runs = project_projection_to_durable_runs(
            &real_session_id,
            provider_id.as_deref(),
            &snapshot.session.updated_at,
            snapshot.last_sequence,
            &projection,
        );
        // Ensure the session is attached and any active run (including turns
        // started locally on Machine A) is bound so remote Approve / Answer / Stop
        // work immediately.
        let key = (folder_id.to_owned(), real_session_id.clone());
        // Release the lock before binding: `bind_snapshot` takes it again.
        let existing = self.sessions.lock().unwrap().get(&key).cloned();
        let bound = match existing {
            Some(existing) => existing,
            None => self.bind_snapshot(folder_id, &real_session_id, &root_str, snapshot)?,
        };
        {
            let mut run_map = self.runs.lock().unwrap();
            for run in &runs {
                if run.state.is_active() {
                    run_map.entry(run.id.clone()).or_insert_with(|| BoundRun {
                        root_path: bound.root_path.clone(),
                        agent_session_id: bound.agent_session_id.clone(),
                        subscription_id: bound.subscription_id.clone(),
                        turn_id: run.id.clone(),
                    });
                }
            }
        }
        Ok(Some(runs))
    }

    fn start_resolve_question(
        &self,
        _root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(bound) = self.runs.lock().unwrap().get(run_id).cloned() else {
            return Ok(HostExecutionMode::Completed);
        };
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        self.request(AgentRequest::ResolveQuestion(ResolveQuestion {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: request_id.to_owned(),
            command_id: None,
            preconditions: Default::default(),
            answers: Some(answers),
            rejected: Some(false),
        }))?;
        Ok(HostExecutionMode::Streaming)
    }
}

/// Projects a full `po-agent` [`AgentProjection`] snapshot (including turns
/// initiated locally on Machine A) into chronological Channel 1 [`DurableRun`]s.
pub fn project_projection_to_durable_runs(
    session_id: &str,
    provider_id: Option<&str>,
    updated_at: &str,
    last_sequence: i64,
    projection: &AgentProjection,
) -> Vec<DurableRun> {
    let mut runs = Vec::with_capacity(projection.turns.len());
    for turn in &projection.turns {
        let turn_id = turn.id.as_str();
        let prompt = projection
            .messages
            .iter()
            .find(|m| m.role == "user" && m.turn_id.as_deref() == Some(turn_id))
            .map(|m| m.text.clone())
            .unwrap_or_default();
        let assistant_text = projection
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && m.turn_id.as_deref() == Some(turn_id))
            .map(|m| m.text.clone())
            .unwrap_or_default();
        let mut tools: Vec<DurableToolCall> = projection
            .activities
            .iter()
            .filter(|a| a.turn_id.as_deref() == Some(turn_id))
            .map(|a| DurableToolCall {
                call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
                name: a.label.clone(),
                input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
                state: match a.status.as_str() {
                    "running" => "executing".into(),
                    "failed" => "failed".into(),
                    "cancelled" => "rejected".into(),
                    _ => "completed".into(),
                },
                output_text: a.output.clone(),
                media: a.media.clone(),
                is_error: a.status == "failed",
            })
            .collect();
        let mut has_pending_approval = false;
        for approval in projection
            .approvals
            .iter()
            .filter(|a| a.turn_id.as_str() == turn_id)
        {
            has_pending_approval = true;
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
                existing.state = "waiting".into();
            } else {
                tools.push(DurableToolCall {
                    call_id: approval.request_id.clone(),
                    name: approval.title.clone(),
                    input: serde_json::json!({
                        "command": approval.command,
                        "path": approval.grant_root,
                    }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                });
            }
        }
        let questions = projection
            .questions
            .iter()
            .filter(|q| q.turn_id.as_str() == turn_id)
            .map(|q| (**q).clone())
            .collect::<Vec<_>>();
        let is_running =
            projection.running_turn_id.as_deref() == Some(turn_id) || turn.status == "running";
        let state = if has_pending_approval {
            DurableRunState::WaitingApproval
        } else if !questions.is_empty() || is_running {
            DurableRunState::Running
        } else {
            match turn.status.as_str() {
                "interrupted" | "cancelled" | "canceled" => DurableRunState::Stopped,
                "failed" => DurableRunState::Failed,
                "outcome-unknown" => DurableRunState::OutcomeUnknown,
                _ => DurableRunState::Succeeded,
            }
        };
        runs.push(DurableRun {
            id: turn.id.clone(),
            session_id: session_id.to_owned(),
            request_id: String::new(),
            provider_id: provider_id.map(str::to_owned),
            prompt,
            state,
            sequence: last_sequence.max(0) as u64,
            assistant_text,
            tools,
            questions,
            created_at: updated_at.to_owned(),
            updated_at: updated_at.to_owned(),
            ..DurableRun::default()
        });
    }
    runs
}

/// An engine failure as Channel 1 says it. An Agent that is not signed in on
/// this computer is `Unauthorized` (not retryable: someone signs it in here
/// first), so the asking computer can offer the sign-in; anything else is a
/// retryable `Unavailable`.
pub fn engine_failure(failure: OperationFailure) -> SessionPortError {
    match failure.code.as_str() {
        "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED" | "AUTH_REQUIRED" | "AUTH_EXPIRED" => {
            SessionPortError::new(SessionPortErrorCode::Unauthorized, failure.message, false)
        }
        _ => SessionPortError::unavailable(failure.message),
    }
}

/// Every runtime the Host can run, each with its own models and modes: the
/// selected one's from `inspection`, any other's from `inspect` (its own
/// inspection). One whose own inspection says it cannot run here (not
/// signed in on this computer, or not runnable) is left out.
pub fn providers_from_inspection(
    inspection: &RuntimeInspection,
    mut inspect: impl FnMut(&str) -> Option<RuntimeInspection>,
) -> Vec<ProviderCapability> {
    let lists = |inspection: &RuntimeInspection| {
        let models: Vec<String> = inspection.models.iter().map(|m| m.id.clone()).collect();
        let modes: Vec<String> = inspection
            .modes
            .as_ref()
            .map(|list| list.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        (models, modes)
    };
    let selected = inspection
        .selected_runtime_id
        .clone()
        .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
    if let Some(catalog) = &inspection.runtimes {
        return catalog
            .iter()
            .filter(|entry| entry.readiness.selectable.unwrap_or(true))
            .filter_map(|entry| {
                let id = entry.descriptor.id.clone();
                let (models, modes) = if selected.as_deref() == Some(id.as_str()) {
                    lists(inspection)
                } else {
                    match inspect(&id) {
                        Some(own) if !runnable(&own) => return None,
                        Some(own) => lists(&own),
                        None => (Vec::new(), Vec::new()),
                    }
                };
                Some(ProviderCapability::from_catalog(
                    id,
                    entry.descriptor.display_name.clone(),
                    entry.descriptor.icon_key.clone(),
                    models,
                    modes,
                ))
            })
            .collect();
    }
    let (models, modes) = lists(inspection);
    inspection
        .runtime
        .as_ref()
        .map(|rt| {
            vec![ProviderCapability::from_catalog(
                rt.id.clone(),
                rt.display_name.clone(),
                rt.icon_key.clone(),
                models,
                modes,
            )]
        })
        .unwrap_or_default()
}

/// A runtime's own inspection lets it run here: not refused for its
/// sign-in, nor otherwise unselectable.
fn runnable(inspection: &RuntimeInspection) -> bool {
    inspection.readiness.as_ref().is_none_or(|readiness| {
        readiness.selectable != Some(false)
            && !matches!(
                readiness.code.as_str(),
                "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED"
            )
    })
}

/// Projects `po-agent`'s [`AgentProjection`] for a turn into Channel 1's
/// [`HostExecutionOutput`], preserving tool [`ActivityMedia`] and pending approvals.
#[cfg(test)]
pub fn project_to_host_output(
    projection: &AgentProjection,
    turn_id: Option<&str>,
) -> HostExecutionOutput {
    let matches_turn = |tid: Option<&str>| match turn_id {
        Some(expected) => tid == Some(expected),
        None => true,
    };
    let assistant_text = projection
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && matches_turn(m.turn_id.as_deref()))
        .map(|m| m.text.clone())
        .unwrap_or_default();
    let mut tools: Vec<DurableToolCall> = projection
        .activities
        .iter()
        .filter(|a| matches_turn(a.turn_id.as_deref()))
        .map(|a| DurableToolCall {
            call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
            name: a.label.clone(),
            input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
            state: match a.status.as_str() {
                "running" => "executing".into(),
                "failed" => "failed".into(),
                "cancelled" => "rejected".into(),
                _ => "completed".into(),
            },
            output_text: a.output.clone(),
            media: a.media.clone(),
            is_error: a.status == "failed",
        })
        .collect();
    let pending_approval = projection
        .approvals
        .iter()
        .find(|a| matches_turn(Some(a.turn_id.as_str())));
    if let Some(approval) = pending_approval {
        if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
            existing.state = "waiting".into();
        } else {
            tools.push(DurableToolCall {
                call_id: approval.request_id.clone(),
                name: approval.title.clone(),
                input: serde_json::json!({
                    "command": approval.command,
                    "path": approval.grant_root,
                }),
                state: "waiting".into(),
                output_text: String::new(),
                media: Vec::new(),
                is_error: false,
            });
        }
    }
    let terminal = projection
        .presentation
        .as_ref()
        .map(|p| p.terminal_state.as_str());
    let state = if pending_approval.is_some() {
        DurableRunState::WaitingApproval
    } else {
        match terminal {
            Some("interrupted") => DurableRunState::Stopped,
            Some("failed") => DurableRunState::Failed,
            _ => DurableRunState::Succeeded,
        }
    };
    HostExecutionOutput {
        assistant_text,
        tools,
        state,
        error_code: (state == DurableRunState::Failed).then(|| "host_runtime_failed".into()),
    }
}

/// Composition-root factory constructing a standalone [`HostAgentExecutor`] for
/// `--puppyone-host` (retained for Phase 3; unused in Phase 1).
#[allow(dead_code)]
pub fn build_runtime_host_agent_executor(
    user_data_path: PathBuf,
    app_version: String,
) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(AgentHostRuntimeDriver::new(user_data_path, app_version));
    Arc::new(RuntimeHostAgentExecutor::new(driver))
}

/// Phase 1 Window-process factory constructing a [`HostAgentExecutor`] backed
/// by the Window process's single shared [`AgentHostHandle`].
pub fn build_window_host_agent_executor(handle: AgentHostHandle) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(AgentHostRuntimeDriver::with_handle(handle));
    Arc::new(RuntimeHostAgentExecutor::new(driver))
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::ActivityMedia;
    use crate::agent::contract::session_port::{
        AgentSessionPort, AttachmentKind, InlineAttachment, InputPart, RunSource,
        SessionControlAction, SessionPortErrorCode, SubmitTurn,
    };
    use crate::workspace::hosts::remote::Hosts;
    use crate::workspace::hosts::testing::{FOLDER, fake_with_agent_executor};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct MockDriver {
        seen_roots: Mutex<Vec<PathBuf>>,
        seen_images: Mutex<Vec<usize>>,
        require_approval: AtomicBool,
        stopped_runs: Mutex<Vec<String>>,
    }

    impl MockDriver {
        fn new(require_approval: bool) -> Self {
            Self {
                seen_roots: Mutex::default(),
                seen_images: Mutex::default(),
                require_approval: AtomicBool::new(require_approval),
                stopped_runs: Mutex::default(),
            }
        }
    }

    impl HostRuntimeDriver for MockDriver {
        fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
            Ok(vec![
                ProviderCapability {
                    id: "puppyone-agent".into(),
                    display_name: "PuppyOne Agent".into(),
                    icon_key: Some("puppyone-agent".into()),
                    models: vec!["claude-sonnet-4".into()],
                    modes: vec!["agent".into()],
                    ..ProviderCapability::default()
                },
                ProviderCapability {
                    id: "codex".into(),
                    display_name: "Codex".into(),
                    icon_key: Some("codex".into()),
                    models: vec!["o3".into()],
                    modes: vec!["agent".into()],
                    ..ProviderCapability::default()
                },
            ])
        }

        fn run_turn(
            &self,
            root_path: &Path,
            ctx: &HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            self.seen_roots
                .lock()
                .unwrap()
                .push(root_path.to_path_buf());
            let imgs = ctx.turn.image_attachments().len();
            self.seen_images.lock().unwrap().push(imgs);
            if self.require_approval.load(Ordering::SeqCst) {
                return Ok(HostExecutionOutput {
                    assistant_text: String::new(),
                    tools: vec![DurableToolCall {
                        call_id: "call-approve-1".into(),
                        name: "bash".into(),
                        input: json!({ "command": "cargo check" }),
                        state: "waiting".into(),
                        output_text: String::new(),
                        media: Vec::new(),
                        is_error: false,
                    }],
                    state: DurableRunState::WaitingApproval,
                    error_code: None,
                });
            }
            Ok(HostExecutionOutput {
                assistant_text: format!(
                    "host-driver:{} (root={}, imgs={imgs})",
                    ctx.turn.prompt_text(),
                    root_path.file_name().unwrap().to_string_lossy()
                ),
                tools: vec![DurableToolCall {
                    call_id: "call-view-1".into(),
                    name: "view_image".into(),
                    input: json!({ "path": "diagram.png" }),
                    state: "completed".into(),
                    output_text: "Loaded diagram.png".into(),
                    media: vec![ActivityMedia {
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                        alt: Some("Diagram".into()),
                    }],
                    is_error: false,
                }],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }

        fn resolve_approval(
            &self,
            _root_path: &Path,
            _run_id: &str,
            call_id: &str,
            allow: bool,
        ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
            Ok(Some(HostExecutionOutput {
                assistant_text: if allow {
                    "Approved and finished.".into()
                } else {
                    "Declined.".into()
                },
                tools: vec![DurableToolCall {
                    call_id: call_id.to_owned(),
                    name: "bash".into(),
                    input: json!({ "command": "cargo check" }),
                    state: if allow { "completed" } else { "rejected" }.into(),
                    output_text: if allow { "ok".into() } else { String::new() },
                    media: Vec::new(),
                    is_error: false,
                }],
                state: if allow {
                    DurableRunState::Succeeded
                } else {
                    DurableRunState::Stopped
                },
                error_code: None,
            }))
        }

        fn stop_run(&self, _root_path: &Path, run_id: &str) -> Result<(), SessionPortError> {
            self.stopped_runs.lock().unwrap().push(run_id.to_owned());
            Ok(())
        }
    }

    /// Each CLI the Host can run is offered with its own models (not the
    /// selected one's); one not signed in on this computer is not offered.
    #[test]
    fn each_runtime_is_offered_with_its_own_models() {
        let inspection = |value: serde_json::Value| -> RuntimeInspection {
            serde_json::from_value(value).unwrap()
        };
        let catalog = inspection(json!({
            "selectedRuntimeId": "codex",
            "runtimes": [
                {"descriptor": {"id": "codex", "displayName": "Codex"},
                 "readiness": {"provider": "codex", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "claude", "displayName": "Claude Code"},
                 "readiness": {"provider": "claude", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "github-copilot", "displayName": "GitHub Copilot"},
                 "readiness": {"provider": "github-copilot", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "cursor", "displayName": "Cursor"},
                 "readiness": {"provider": "cursor", "status": "not-installed", "code": "RUNTIME_NOT_INSTALLED",
                               "message": "", "selectable": false}},
            ],
            "models": [{"id": "gpt-5.4", "model": "gpt-5.4"}],
        }));
        let mut asked = Vec::new();
        let offered = providers_from_inspection(&catalog, |id| {
            asked.push(id.to_owned());
            match id {
                "claude" => Some(inspection(json!({
                    "models": [{"id": "sonnet", "model": "sonnet"}, {"id": "opus", "model": "opus"}],
                }))),
                "github-copilot" => Some(inspection(json!({
                    "readiness": {"provider": "github-copilot", "status": "installed-not-authenticated",
                                  "code": "AUTHENTICATION_REQUIRED", "message": "", "selectable": false},
                }))),
                _ => None,
            }
        });
        assert_eq!(asked, ["claude", "github-copilot"]);
        let ids: Vec<&str> = offered.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["codex", "claude"]);
        assert_eq!(offered[0].models, ["gpt-5.4"]);
        assert_eq!(offered[1].models, ["sonnet", "opus"]);
    }

    #[test]
    fn an_agent_not_signed_in_here_is_unauthorized() {
        let failure = |code: &str| OperationFailure {
            code: code.into(),
            message: "Sign in to Codex, then try again.".into(),
            retryable: true,
            ..OperationFailure::default()
        };
        for code in [
            "AUTHENTICATION_REQUIRED",
            "AUTHENTICATION_EXPIRED",
            "AUTH_REQUIRED",
            "AUTH_EXPIRED",
        ] {
            let error = engine_failure(failure(code));
            assert_eq!(error.code, SessionPortErrorCode::Unauthorized, "{code}");
            assert!(!error.retryable, "{code}: someone signs in first");
            assert_eq!(error.message, "Sign in to Codex, then try again.");
        }
        let other = engine_failure(failure("RUNTIME_UNAVAILABLE"));
        assert_eq!(other.code, SessionPortErrorCode::Unavailable);
        assert!(other.retryable);
    }

    #[test]
    fn denies_execution_when_folder_root_is_missing_or_not_a_directory() {
        let driver = Arc::new(MockDriver::new(false));
        let executor = RuntimeHostAgentExecutor::new(driver.clone());
        let turn = SubmitTurn {
            request_id: "req-ungranted".into(),
            parts: vec![InputPart::Text {
                text: "hello".into(),
            }],
            ..SubmitTurn::default()
        };

        let missing = executor
            .execute(HostExecutionContext {
                folder_id: "f-1".into(),
                folder_root: None,
                run_id: "run-1".into(),
                session_id: "sess-1".into(),
                turn: turn.clone(),
            })
            .unwrap_err();
        assert_eq!(missing.code, SessionPortErrorCode::PermissionDenied);

        let file_temp = tempfile::NamedTempFile::new().unwrap();
        let not_dir = executor
            .execute(HostExecutionContext {
                folder_id: "f-1".into(),
                folder_root: Some(file_temp.path().to_path_buf()),
                run_id: "run-2".into(),
                session_id: "sess-1".into(),
                turn,
            })
            .unwrap_err();
        assert_eq!(not_dir.code, SessionPortErrorCode::PermissionDenied);
        assert!(driver.seen_roots.lock().unwrap().is_empty());
    }

    #[test]
    fn discovers_providers_and_executes_multimodal_turn_over_russh_with_host_resolved_root() {
        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        let canonical = crate::platform::paths::canonical_user_path(&shared_root).unwrap();

        let driver = Arc::new(MockDriver::new(false));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let caps = port.capabilities();
        assert_eq!(caps.providers.len(), 2);
        assert_eq!(caps.providers[0].id, "puppyone-agent");

        let run = port
            .submit(SubmitTurn {
                request_id: "req-host-1".into(),
                provider_id: Some("puppyone-agent".into()),
                parts: vec![
                    InputPart::Text {
                        text: "Inspect diagram".into(),
                    },
                    InputPart::Attachment(InlineAttachment {
                        kind: AttachmentKind::Image,
                        name: "diagram.png".into(),
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                    }),
                ],
                ..SubmitTurn::default()
            })
            .expect("multimodal turn over russh");

        assert_eq!(run.state, DurableRunState::Succeeded);
        assert!(run.assistant_text.contains("host-driver:Inspect diagram"));
        assert!(run.assistant_text.contains("root=granted-repo"));
        assert!(run.assistant_text.contains("imgs=1"));
        assert_eq!(run.tools.len(), 1);
        assert_eq!(run.tools[0].media.len(), 1);
        assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
        assert_eq!(driver.seen_images.lock().unwrap().as_slice(), &[1]);
    }

    #[test]
    fn forwards_approval_resolution_and_stop_to_runtime_driver_over_russh() {
        let temp = tempfile::tempdir().unwrap();
        let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();

        let driver = Arc::new(MockDriver::new(true));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical, executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let waiting = port
            .submit(SubmitTurn {
                request_id: "req-approve-1".into(),
                parts: vec![InputPart::Text {
                    text: "Run cargo check".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("waiting approval run");
        assert_eq!(waiting.state, DurableRunState::WaitingApproval);

        let resumed = port
            .control(
                &waiting.id,
                SessionControlAction::ResolveApproval {
                    call_id: "call-approve-1".into(),
                    decision_id: "dec-1".into(),
                    allow: true,
                    decision: None,
                },
            )
            .expect("approval forwarded to runtime driver");
        assert_eq!(resumed.state, DurableRunState::Succeeded);
        assert_eq!(resumed.assistant_text, "Approved and finished.");

        let waiting2 = port
            .submit(SubmitTurn {
                request_id: "req-stop-1".into(),
                parts: vec![InputPart::Text {
                    text: "Another command".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("second waiting run");
        let stopped = port
            .control(&waiting2.id, SessionControlAction::Stop)
            .expect("stop forwarded");
        assert_eq!(stopped.state, DurableRunState::Stopped);
        assert_eq!(
            driver.stopped_runs.lock().unwrap().as_slice(),
            &[waiting2.id]
        );
    }

    #[test]
    fn maps_agent_projection_to_host_execution_output_preserving_media_and_approvals() {
        let display = AgentDisplay::from_value(&json!({
            "schemaVersion": 1,
            "sessionState": "active",
            "lastSequence": 5,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false },
            "missingRanges": [],
            "messages": [
                {
                    "id": "m-1",
                    "turnId": "t-1",
                    "itemId": null,
                    "role": "assistant",
                    "text": "Checked the screenshot.",
                    "streaming": false,
                    "terminalState": "completed",
                    "sequence": 4,
                    "updatedSequence": 4
                }
            ],
            "activities": [
                {
                    "id": "a-1",
                    "turnId": "t-1",
                    "itemId": "call-shot",
                    "kind": "tool",
                    "label": "browser_screenshot",
                    "status": "completed",
                    "detail": { "path": "out.png" },
                    "output": "Captured",
                    "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Shot" }],
                    "sequence": 2,
                    "updatedSequence": 2
                }
            ],
            "approvals": [],
            "questions": [],
            "turns": [],
            "parts": [],
            "rows": [],
            "connectionStatus": null,
            "runningTurnId": null,
            "terminalState": "completed",
            "usage": null,
            "presentation": {
                "phase": "ready",
                "terminalState": "completed",
                "pendingPrompt": null,
                "submitting": false,
                "stopping": false
            }
        }))
        .unwrap();
        let proj = AgentProjection::project(&display, None).unwrap();
        let out = project_to_host_output(&proj, Some("t-1"));
        assert_eq!(out.state, DurableRunState::Succeeded);
        assert_eq!(out.assistant_text, "Checked the screenshot.");
        assert_eq!(out.tools.len(), 1);
        assert_eq!(out.tools[0].call_id, "call-shot");
        assert_eq!(out.tools[0].media.len(), 1);
        assert_eq!(out.tools[0].media[0].mime_type, "image/png");
    }

    fn make_display(value: Value) -> AgentDisplay {
        AgentDisplay::from_value(&value).expect("valid test display")
    }

    fn make_snapshot(
        session_id: &str,
        stream_id: &str,
        revision: i64,
        display: AgentDisplay,
    ) -> SessionSnapshot {
        use crate::agent::contract::dto::{SessionControl, SessionCursor, SessionMetadata};
        SessionSnapshot {
            display,
            session: SessionMetadata {
                id: session_id.into(),
                instance_id: Some("inst-1".into()),
                ..Default::default()
            },
            runtime: None,
            account: None,
            providers: None,
            models: Vec::new(),
            modes: None,
            commands: None,
            capabilities: None,
            partial: false,
            first_available_sequence: 0,
            last_sequence: revision,
            cursor: SessionCursor {
                stream_id: stream_id.into(),
                revision,
            },
            control: SessionControl::default(),
            events: Vec::new(),
        }
    }

    struct RecordingFeedControl {
        acks: Mutex<Vec<FeedAck>>,
        resync_calls: Mutex<usize>,
        resync_queue: Mutex<std::collections::VecDeque<SessionSnapshot>>,
    }

    impl RecordingFeedControl {
        fn new(snapshots: Vec<SessionSnapshot>) -> Self {
            Self {
                acks: Mutex::default(),
                resync_calls: Mutex::new(0),
                resync_queue: Mutex::new(snapshots.into()),
            }
        }
    }

    impl FeedControl for RecordingFeedControl {
        fn acknowledge_feed(&self, ack: FeedAck) {
            self.acks.lock().unwrap().push(ack);
        }

        fn resync_once(
            &self,
            _root_path: &str,
            _session_id: &str,
        ) -> Result<Box<SessionSnapshot>, SessionPortError> {
            *self.resync_calls.lock().unwrap() += 1;
            self.resync_queue
                .lock()
                .unwrap()
                .pop_front()
                .map(Box::new)
                .ok_or_else(|| SessionPortError::unavailable("no queued resync snapshot"))
        }
    }

    struct DispatcherAttachExecutor {
        dispatcher: Arc<SessionFrameDispatcher>,
        subscription_id: String,
    }

    impl HostAgentExecutor for DispatcherAttachExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability {
                id: "puppyone-agent".into(),
                display_name: "PuppyOne Agent".into(),
                ..Default::default()
            }]
        }

        fn execute(
            &self,
            _: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            ctx: HostExecutionContext,
            sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.dispatcher
                .begin_run(&self.subscription_id, ctx.run_id.clone(), sink)?;
            self.dispatcher
                .bind_turn_id(&self.subscription_id, &ctx.run_id, "turn-1".into());
            Ok(HostExecutionMode::Streaming)
        }

        fn start_resolve_approval(
            &self,
            _folder_id: &str,
            run_id: &str,
            _call_id: &str,
            _allow: bool,
            sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.dispatcher
                .resume_after_approval(&self.subscription_id, run_id, "turn-1", sink);
            Ok(HostExecutionMode::Streaming)
        }
    }

    #[test]
    fn session_frame_dispatcher_streams_delta_patches_with_zero_resume_calls_and_acks_every_frame()
    {
        use crate::agent::contract::display_state::{
            create_agent_display_patch, create_empty_agent_display,
        };
        use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
        use crate::agent::contract::session_port::RunEventKind;
        use crate::workspace::hosts::agent_session::HostAgentSessionService;
        use crate::workspace::hosts::agent_session::protocol::{
            AgentSessionRequest, AgentSessionResponse,
        };

        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        let d0 = create_empty_agent_display();
        let baseline = make_snapshot("agent-sess-1", "stream-A", 0, d0.clone());
        dispatcher
            .register_subscription(
                "/tmp/repo".into(),
                "agent-sess-1".into(),
                Some("inst-1".into()),
                "sub-1".into(),
                &baseline,
            )
            .expect("register baseline");

        let service = HostAgentSessionService::new(Arc::new(DispatcherAttachExecutor {
            dispatcher: dispatcher.clone(),
            subscription_id: "sub-1".into(),
        }));
        let AgentSessionResponse::Run { run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Submit {
                    turn: SubmitTurn {
                        request_id: "req-delta-1".into(),
                        provider_id: Some("puppyone-agent".into()),
                        parts: vec![InputPart::Text {
                            text: "Check build".into(),
                        }],
                        ..Default::default()
                    },
                },
            )
            .expect("non-blocking submit")
        else {
            panic!("expected Run");
        };
        assert_eq!(run.state, DurableRunState::Running);
        assert_eq!(run.sequence, 0);

        let control = RecordingFeedControl::new(Vec::new());
        let session_meta = || {
            Box::new(SessionMetadata {
                id: "agent-sess-1".into(),
                instance_id: Some("inst-1".into()),
                ..Default::default()
            })
        };

        // Delta 1 (rev 0 -> 1): streaming assistant prefix "Checking "
        let d1 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 1,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking ", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 1
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 0,
                revision: 1,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d0, &d1,
                )),
                session: session_meta(),
            },
            &control,
        );

        // Delta 2 (rev 1 -> 2): tool started + screenshot ActivityMedia + pending approval
        let d2 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 2,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking layout...", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 2
            }],
            "activities": [{
                "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
                "label": "browser_screenshot", "status": "running",
                "detail": { "path": "shot.png" }, "output": "",
                "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
                "sequence": 2, "updatedSequence": 2
            }],
            "approvals": [{
                "requestId": "call-shot", "turnId": "turn-1", "itemId": "call-shot",
                "kind": "command", "title": "browser_screenshot", "command": null,
                "cwd": null, "commandActions": [], "networkApprovalContext": null,
                "grantRoot": "shot.png", "policyChangeRequested": false, "reason": null,
                "availableDecisions": ["accept", "decline"], "sequence": 2
            }],
            "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1", "a-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "waiting", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 1,
                revision: 2,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d1, &d2,
                )),
                session: session_meta(),
            },
            &control,
        );

        let AgentSessionResponse::Events { events: mid_events } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: 0,
                },
            )
            .expect("mid-stream events")
        else {
            panic!("expected Events");
        };
        assert!(
            mid_events.iter().any(
                |e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "Checking ")
            )
        );
        assert!(
            mid_events.iter().any(
                |e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "layout...")
            )
        );
        assert!(mid_events.iter().any(|e| matches!(
            &e.kind,
            RunEventKind::StateChanged {
                state: DurableRunState::WaitingApproval,
                ..
            }
        )));
        let mid_cursor = mid_events.last().unwrap().seq;

        // Approve & resume streaming (non-blocking).
        let AgentSessionResponse::Run { run: resumed_run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Control {
                    run_id: run.id.clone(),
                    action: SessionControlAction::ResolveApproval {
                        call_id: "call-shot".into(),
                        decision_id: "dec-1".into(),
                        allow: true,
                        decision: None,
                    },
                },
            )
            .expect("resolve approval")
        else {
            panic!("expected Run");
        };
        assert_eq!(resumed_run.state, DurableRunState::Running);

        // Delta 3 (rev 2 -> 3): approval cleared, tool completed with media, final text + completion.
        let d3 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 3,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking layout... Done!", "streaming": false, "terminalState": "completed",
                "sequence": 1, "updatedSequence": 3
            }],
            "activities": [{
                "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
                "label": "browser_screenshot", "status": "completed",
                "detail": { "path": "shot.png" }, "output": "Captured",
                "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
                "sequence": 2, "updatedSequence": 3
            }],
            "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 3, "partIds": ["m-1", "a-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": null, "terminalState": "completed", "usage": null,
            "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 2,
                revision: 3,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d2, &d3,
                )),
                session: session_meta(),
            },
            &control,
        );

        let AgentSessionResponse::Events {
            events: tail_events,
        } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: mid_cursor,
                },
            )
            .expect("tail events")
        else {
            panic!("expected Events");
        };
        assert!(tail_events.iter().any(|e| matches!(
            &e.kind,
            RunEventKind::ToolCompleted { tool } if tool.media.len() == 1 && tool.media[0].mime_type == "image/png"
        )));
        assert!(
            tail_events
                .iter()
                .any(|e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == " Done!"))
        );
        assert!(matches!(
            tail_events.last().map(|e| &e.kind),
            Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Checking layout... Done!"
        ));

        // CRITICAL INVARIANT: ZERO ResumeSession calls on the hot path, and every Delta acknowledged!
        assert_eq!(*control.resync_calls.lock().unwrap(), 0);
        let ack_revs: Vec<i64> = control
            .acks
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.revision)
            .collect();
        assert_eq!(ack_revs, vec![1, 2, 3]);
    }

    #[test]
    fn session_frame_dispatcher_recovers_with_one_shot_resync_on_gap_or_resync_required() {
        use crate::agent::contract::display_state::{
            create_agent_display_patch, create_empty_agent_display,
        };
        use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
        use crate::agent::contract::session_port::RunEventKind;
        use crate::workspace::hosts::agent_session::HostAgentSessionService;
        use crate::workspace::hosts::agent_session::protocol::{
            AgentSessionRequest, AgentSessionResponse,
        };

        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        let d0 = create_empty_agent_display();
        dispatcher
            .register_subscription(
                "/tmp/repo".into(),
                "agent-sess-gap".into(),
                Some("inst-1".into()),
                "sub-gap".into(),
                &make_snapshot("agent-sess-gap", "stream-1", 0, d0.clone()),
            )
            .expect("register baseline");

        let service = HostAgentSessionService::new(Arc::new(DispatcherAttachExecutor {
            dispatcher: dispatcher.clone(),
            subscription_id: "sub-gap".into(),
        }));
        let AgentSessionResponse::Run { run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Submit {
                    turn: SubmitTurn {
                        request_id: "req-gap-1".into(),
                        provider_id: Some("puppyone-agent".into()),
                        parts: vec![InputPart::Text { text: "Go".into() }],
                        ..Default::default()
                    },
                },
            )
            .expect("submit")
        else {
            panic!("expected Run");
        };

        let d_resync1 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 5,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered ", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 5
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        let d_cont = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 6,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered seamlessly", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 6
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        let d_final = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 8,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered seamlessly!", "streaming": false, "terminalState": "completed",
                "sequence": 1, "updatedSequence": 8
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 8, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": null, "terminalState": "completed", "usage": null,
            "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));

        let control = RecordingFeedControl::new(vec![
            make_snapshot("agent-sess-gap", "stream-1", 5, d_resync1.clone()),
            make_snapshot("agent-sess-gap", "stream-2", 8, d_final.clone()),
        ]);

        // 1. Revision gap (`base_revision: 4 != 0`) triggers ONE-SHOT resync to rev 5.
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-1".into(),
                base_revision: 4,
                revision: 5,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(json!({})),
                session: Box::new(SessionMetadata {
                    id: "agent-sess-gap".into(),
                    ..Default::default()
                }),
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 1);

        // 2. Subsequent contiguous Delta (rev 5 -> 6) applies in-memory with ZERO extra resync!
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-1".into(),
                base_revision: 5,
                revision: 6,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d_resync1, &d_cont,
                )),
                session: Box::new(SessionMetadata {
                    id: "agent-sess-gap".into(),
                    ..Default::default()
                }),
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 1);

        // 3. Explicit `ResyncRequired` triggers ONE-SHOT resync to rev 8 (terminal).
        dispatcher.handle_frame(
            SessionFrame::ResyncRequired {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-2".into(),
                revision: 8,
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 2);

        let AgentSessionResponse::Events { events } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: 0,
                },
            )
            .expect("events")
        else {
            panic!("expected Events");
        };
        let deltas: Vec<&str> = events
            .iter()
            .filter_map(|e| match &e.kind {
                RunEventKind::TextDelta { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, vec!["Recovered ", "seamlessly", "!"]);
        assert!(matches!(
            events.last().map(|e| &e.kind),
            Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Recovered seamlessly!"
        ));
    }

    #[test]
    fn runtime_host_agent_executor_streams_incremental_deltas_over_real_russh() {
        use crate::agent::contract::session_port::{RunEventKind, apply_run_event};

        struct StreamingDriver {
            seen_roots: Mutex<Vec<PathBuf>>,
        }

        impl HostRuntimeDriver for StreamingDriver {
            fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
                Ok(vec![ProviderCapability {
                    id: "puppyone-agent".into(),
                    display_name: "PuppyOne Agent".into(),
                    ..Default::default()
                }])
            }

            fn run_turn(
                &self,
                _: &Path,
                _: &HostExecutionContext,
            ) -> Result<HostExecutionOutput, SessionPortError> {
                unreachable!("uses start_turn")
            }

            fn resolve_approval(
                &self,
                _: &Path,
                _: &str,
                _: &str,
                _: bool,
            ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
                Ok(None)
            }

            fn start_turn(
                &self,
                root_path: &Path,
                _ctx: &HostExecutionContext,
                sink: HostRunSink,
            ) -> Result<HostExecutionMode, SessionPortError> {
                self.seen_roots
                    .lock()
                    .unwrap()
                    .push(root_path.to_path_buf());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Stream ".into(),
                    });
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "ready!".into(),
                    });
                    sink.finish(DurableRunState::Succeeded, None);
                });
                Ok(HostExecutionMode::Streaming)
            }

            fn stop_run(&self, _: &Path, _: &str) -> Result<(), SessionPortError> {
                Ok(())
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let driver = Arc::new(StreamingDriver {
            seen_roots: Mutex::default(),
        });
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port");

        let mut replica = port
            .submit(SubmitTurn {
                request_id: "req-stream-russh-1".into(),
                provider_id: Some("puppyone-agent".into()),
                parts: vec![InputPart::Text {
                    text: "Stream test".into(),
                }],
                ..Default::default()
            })
            .expect("immediate submit");
        assert_eq!(replica.state, DurableRunState::Running);
        assert_eq!(replica.sequence, 0);

        let mut observed_chunks = Vec::new();
        while !replica.state.is_terminal() {
            let batch = port
                .poll_events(&replica.id, replica.sequence)
                .expect("long-poll events");
            for ev in &batch {
                if let RunEventKind::TextDelta { delta } = &ev.kind {
                    observed_chunks.push(delta.clone());
                }
                apply_run_event(&mut replica, ev);
            }
        }
        assert_eq!(observed_chunks, vec!["Stream ", "ready!"]);
        assert_eq!(replica.assistant_text, "Stream ready!");
        assert_eq!(replica.state, DurableRunState::Succeeded);
        assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
    }

    /// A host whose Agent service records conversations into `db_path`. With
    /// `resume_fails`, every native resume fails, so only the record can
    /// answer a read.
    fn start_recording_host(db_path: PathBuf, resume_fails: bool) -> AgentHostHandle {
        use crate::agent::application::agent_requests::AgentRequests;
        use crate::agent::application::tests::harness::{HarnessOptions, create_service_harness};
        use crate::agent::domain::agent_error::AgentError;
        use crate::agent::host::agent_host::{AgentHostServices, window_root_authorizer};
        use crate::agent::storage::chat_record_store::ChatRecordStore;
        AgentHostHandle::start(Box::new(move |roots| {
            let harness = create_service_harness(HarnessOptions {
                answer_turns: true,
                chat_records: Some(std::rc::Rc::new(ChatRecordStore::open(db_path))),
                resume_session_error: resume_fails
                    .then(|| AgentError::new("The native conversation is gone.")),
                ..HarnessOptions::default()
            });
            Ok(AgentHostServices {
                requests: AgentRequests {
                    agent_service: std::rc::Rc::new(harness.service.clone()),
                    local_agent_inventory: None,
                    authorize_workspace_root: window_root_authorizer(roots),
                    resolve_workspace_resource: None,
                    attachment_store: None,
                    pick_workspace_paths: None,
                },
                service: harness.service,
                attachment_store: None,
            })
        }))
        .expect("host")
    }

    /// Phase 3 of chat records (ADR-026): another computer reads a conversation
    /// from this computer's own `chats.sqlite`. The read starts no CLI here
    /// (every native resume fails on the restarted host), and the reading
    /// computer keeps no copy.
    #[test]
    fn another_computer_reads_a_conversation_from_this_computers_records_without_its_cli() {
        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        let root = shared_root.canonicalize().unwrap();
        let root_str = root.to_string_lossy().into_owned();
        let db_path = temp.path().join("machine-a/agent-runtime/chats.sqlite");

        // On this computer (A), its own window records a conversation.
        let host = start_recording_host(db_path.clone(), false);
        host.open_window(1, Box::new(|_event: AgentEvent| {}));
        host.authorize_roots(1, [root_str.clone()]);
        let created = runtime()
            .block_on(host.request(
                1,
                AgentRequest::CreateSession(CreateSession {
                    root_path: root_str.clone(),
                    runtime_id: Some("codex".into()),
                    ..CreateSession::default()
                }),
            ))
            .expect("create");
        let AgentResponse::Snapshot(created) = created else {
            panic!("expected a snapshot");
        };
        let session_id = created.session.id.clone();
        runtime()
            .block_on(host.request(
                1,
                AgentRequest::StartTurn(StartTurn {
                    root_path: root_str.clone(),
                    session_id: session_id.clone(),
                    prompt: "Summarize the shared notes".into(),
                    ..StartTurn::default()
                }),
            ))
            .expect("turn");
        runtime().block_on(host.shutdown());

        // A restarts; its CLI can no longer resume anything. B connects.
        let host = start_recording_host(db_path.clone(), true);
        host.configure_remote_guest(HOST_VIRTUAL_WINDOW_ID, [root_str.clone()]);
        let executor = build_window_host_agent_executor(host.clone());
        let cloud = fake_with_agent_executor(root.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let listed = port.list_sessions(10).expect("list");
        assert!(
            listed
                .iter()
                .any(|s| s.id == session_id && s.title.is_some()),
            "B lists A's recorded conversation: {listed:?}"
        );
        let runs = port.get_runs(&session_id).expect("B reads the record");
        assert_eq!(runs.len(), 1, "one recorded turn: {runs:?}");
        assert!(runs[0].prompt.contains("Summarize the shared notes"));
        assert!(
            !runs[0].assistant_text.is_empty(),
            "the recorded answer comes back"
        );
        runtime().block_on(host.shutdown());

        // Only A keeps the record.
        let copies: Vec<PathBuf> = walk_files(temp.path())
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| n == "chats.sqlite"))
            .collect();
        assert_eq!(copies, vec![db_path]);
    }

    fn walk_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk_files(&path));
            } else {
                out.push(path);
            }
        }
        out
    }
}
