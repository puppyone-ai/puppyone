//! Host-side Channel 1 daemon (`HostAgentSessionService`) serving the
//! `puppyone-agent-session` SSH subsystem.
//!
//! Enforces `Capability::Agent` on every request, isolates durable session/run
//! state strictly per `folder_id`, deduplicates retries by `request_id`, and
//! serves cursor-ordered (`after_seq`) events across reconnects.
use super::artifact_discovery::{WorkspaceArtifactSnapshot, diff_turn_artifacts};
use super::protocol::{
    AgentSessionRequest, AgentSessionResponse, MAX_AGENT_SESSION_LINE_BYTES,
    MAX_SESSION_REQUESTS_IN_FLIGHT, WireRequest, WireResponse,
};
use crate::agent::contract::session_port::{
    ArtifactSource, DurableRun, DurableRunState, DurableToolCall, MachineCapabilities,
    ProviderCapability, RunArtifact, RunEvent, RunEventKind, SessionControlAction,
    SessionPortError, SessionSummary, SubmitTurn, extract_explicit_markdown_artifact_paths,
};
use crate::workspace::hosts::lines::Allow;
use crate::workspace::hosts::protocol::{Capability, is_agent_launcher};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// Maximum retained incremental events per run before falling back to a `Reset`
/// snapshot for severely lagging cursors.
const MAX_RETAINED_EVENTS_PER_RUN: usize = 512;

/// Maximum duration a `PollEvents` RPC blocks waiting for live streaming deltas
/// before returning an empty heartbeat batch. Strictly shorter than
/// `RemoteAgentSessionClient::REQUEST_TIMEOUT` (60s).
const LONG_POLL_TIMEOUT: Duration = Duration::from_secs(15);

/// Wake interval inside long-poll wait so mid-stream consent revocation or SSH
/// disconnect cancels promptly even while no agent deltas arrive.
const LONG_POLL_SLICE: Duration = Duration::from_millis(150);

/// Authoritative host-side resolver mapping a granted `folder_id` to its local
/// canonical root path (never supplied by the remote peer).
pub type RootResolver = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// Input passed to a [`HostAgentExecutor`] for one admitted turn.
#[derive(Clone, Debug)]
pub struct HostExecutionContext {
    pub folder_id: String,
    /// Host-resolved local folder root when the grant is active and admits
    /// `Capability::Agent`. Never supplied by the remote peer.
    pub folder_root: Option<PathBuf>,
    pub run_id: String,
    pub session_id: String,
    pub turn: SubmitTurn,
}

/// Outcome returned by a [`HostAgentExecutor`] for a turn or approval resumption.
#[derive(Clone, Debug)]
pub struct HostExecutionOutput {
    pub assistant_text: String,
    pub tools: Vec<DurableToolCall>,
    pub state: DurableRunState,
    pub error_code: Option<String>,
}

/// Execution mode reported by [`HostAgentExecutor::start_turn`] and
/// [`HostAgentExecutor::start_resolve_approval`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostExecutionMode {
    /// The executor already delivered its complete turn output synchronously
    /// into the [`HostRunSink`] before returning.
    Completed,
    /// The executor accepted the turn and is streaming live deltas
    /// asynchronously into the [`HostRunSink`].
    Streaming,
}

/// Thread-safe event sink owned by [`HostAgentSessionService`] and handed to
/// streaming [`HostAgentExecutor`] implementations.
///
/// Every incremental delta emitted here updates the host's authoritative
/// [`DurableRun`], appends a strictly sequenced [`RunEvent`], and immediately
/// wakes any long-polling `PollEvents` clients via the service's [`Condvar`].
#[derive(Clone)]
pub struct HostRunSink {
    folders: Arc<Mutex<HashMap<String, FolderStore>>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
    folder_id: String,
    run_id: String,
}

impl HostRunSink {
    /// Emits one incremental Channel 1 event (`TextDelta`, `Tool*`, `StateChanged`)
    /// onto the run and wakes waiting long-pollers. Returns `false` if the run
    /// does not exist or is already terminal.
    pub fn emit(&self, kind: RunEventKind) -> bool {
        match kind {
            RunEventKind::Terminal { run } => {
                return self.finish(run.state, run.error_code);
            }
            RunEventKind::StateChanged { state, error_code } if state.is_terminal() => {
                return self.finish(state, error_code);
            }
            RunEventKind::Reset { .. } => return false,
            _ => {}
        }

        let now = now_rfc3339();
        let emitted = {
            let mut folders = self.folders.lock().unwrap();
            let Some(store) = folders.get_mut(&self.folder_id) else {
                return false;
            };
            let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
                return false;
            };
            if run.state.is_terminal() {
                return false;
            }
            match &kind {
                RunEventKind::TextDelta { delta } => {
                    if delta.is_empty() {
                        return false;
                    }
                    run.assistant_text.push_str(delta);
                }
                RunEventKind::ToolStarted { tool }
                | RunEventKind::ToolUpdated { tool }
                | RunEventKind::ToolCompleted { tool } => {
                    upsert_durable_tool(&mut run.tools, tool.clone());
                }
                RunEventKind::QuestionsUpdated { questions } => {
                    run.questions = questions.clone();
                }
                RunEventKind::ArtifactPublished { artifact } => {
                    upsert_durable_artifact(&mut run.artifacts, artifact.clone());
                }
                RunEventKind::StateChanged { state, error_code } => {
                    run.state = *state;
                    if error_code.is_some() {
                        run.error_code = error_code.clone();
                    }
                }
                RunEventKind::Reset { .. } | RunEventKind::Terminal { .. } => unreachable!(),
            }
            run.updated_at = now;
            store.append_event(&self.run_id, kind);
            true
        };
        if emitted {
            notify_signal(&self.signal);
        }
        emitted
    }

    /// Transitions the run to a terminal state, appends a `Terminal` event,
    /// and wakes waiting long-pollers. Returns `false` if already terminal.
    pub fn finish(&self, state: DurableRunState, error_code: Option<String>) -> bool {
        if !state.is_terminal() {
            return self.emit(RunEventKind::StateChanged { state, error_code });
        }
        // Perform any Turn FS-Diff workspace scan OFF-LOCK so long-pollers and
        // other folders never stall on filesystem traversal.
        let pending_scan = {
            let mut folders = self.folders.lock().unwrap();
            let Some(store) = folders.get_mut(&self.folder_id) else {
                return false;
            };
            let before = store.artifact_snapshots_by_run.remove(&self.run_id);
            if state != DurableRunState::Succeeded {
                None
            } else if let (Some(before), Some(run)) = (before, store.runs_by_id.get(&self.run_id)) {
                if run.state.is_terminal() {
                    None
                } else {
                    let excluded = collect_excluded_artifact_paths(
                        &run.artifacts,
                        &run.assistant_text,
                        Some(before.root()),
                    );
                    Some((before, excluded))
                }
            } else {
                None
            }
        };
        let discovered = pending_scan
            .map(|(before, excluded)| {
                let after = WorkspaceArtifactSnapshot::capture(before.root());
                diff_turn_artifacts(&before, &after, &self.run_id, &excluded)
            })
            .unwrap_or_default();

        let now = now_rfc3339();
        let finished = {
            let mut folders = self.folders.lock().unwrap();
            let Some(store) = folders.get_mut(&self.folder_id) else {
                return false;
            };
            let Some(run) = store.runs_by_id.get(&self.run_id) else {
                return false;
            };
            if run.state.is_terminal() {
                return false;
            }
            for artifact in discovered {
                if let Some(run) = store.runs_by_id.get_mut(&self.run_id) {
                    upsert_durable_artifact(&mut run.artifacts, artifact.clone());
                }
                store.append_event(&self.run_id, RunEventKind::ArtifactPublished { artifact });
            }
            let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
                return false;
            };
            run.state = state;
            if error_code.is_some() {
                run.error_code = error_code;
            }
            run.updated_at = now;
            let mut snapshot = run.clone();
            snapshot.sequence += 1;
            store.append_event(
                &self.run_id,
                RunEventKind::Terminal {
                    run: Box::new(snapshot),
                },
            );
            true
        };
        if finished {
            notify_signal(&self.signal);
        }
        finished
    }

    /// Marks the run as `Failed` with the structured error code and wakes waiters.
    pub fn fail(&self, err: SessionPortError) -> bool {
        self.finish(DurableRunState::Failed, Some(format!("{:?}", err.code)))
    }

    /// Applies a complete synchronous [`HostExecutionOutput`] (or error) atomically
    /// and wakes waiters.
    pub fn complete_with_output(&self, outcome: Result<HostExecutionOutput, SessionPortError>) {
        let is_succeeded = matches!(
            &outcome,
            Ok(out) if out.state == DurableRunState::Succeeded
        );
        let is_terminal =
            outcome.is_err() || matches!(&outcome, Ok(out) if out.state.is_terminal());
        let pending_scan = if is_terminal {
            let mut folders = self.folders.lock().unwrap();
            let before = folders
                .get_mut(&self.folder_id)
                .and_then(|s| s.artifact_snapshots_by_run.remove(&self.run_id));
            if is_succeeded
                && let (Some(before), Ok(out)) = (before, &outcome)
                && let Some(run) = folders
                    .get(&self.folder_id)
                    .and_then(|s| s.runs_by_id.get(&self.run_id))
                && !run.state.is_terminal()
            {
                let mut combined_text = run.assistant_text.clone();
                combined_text.push_str(&out.assistant_text);
                let excluded = collect_excluded_artifact_paths(
                    &run.artifacts,
                    &combined_text,
                    Some(before.root()),
                );
                Some((before, excluded))
            } else {
                None
            }
        } else {
            None
        };
        let discovered = pending_scan
            .map(|(before, excluded)| {
                let after = WorkspaceArtifactSnapshot::capture(before.root());
                diff_turn_artifacts(&before, &after, &self.run_id, &excluded)
            })
            .unwrap_or_default();

        let updated = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(self.folder_id.clone()).or_default();
            apply_outcome_to_store(store, &self.run_id, outcome, discovered)
        };
        if updated {
            notify_signal(&self.signal);
        }
    }

    /// Returns `true` once the run has reached a terminal state (e.g. `Stopped`).
    pub fn is_terminal(&self) -> bool {
        let folders = self.folders.lock().unwrap();
        folders
            .get(&self.folder_id)
            .and_then(|s| s.runs_by_id.get(&self.run_id))
            .is_none_or(|run| run.state.is_terminal())
    }
}

/// Pluggable host-side runtime executor driven by [`HostAgentSessionService`].
///
/// Production uses [`DefaultHostAgentExecutor`] (or `RuntimeHostAgentExecutor`
/// injected by the desktop composition root) for non-blocking streaming;
/// synchronous unit tests can implement [`Self::execute`] and rely on the
/// default [`Self::start_turn`] bridge.
pub trait HostAgentExecutor: Send + Sync {
    fn providers(&self) -> Vec<ProviderCapability>;
    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError>;
    fn resolve_approval(
        &self,
        _folder_id: &str,
        _run_id: &str,
        _call_id: &str,
        _allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        Ok(None)
    }

    /// Starts a turn, optionally returning [`HostExecutionMode::Streaming`]
    /// immediately while pushing incremental deltas into `sink`.
    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let outcome = self.execute(ctx);
        sink.complete_with_output(outcome);
        Ok(HostExecutionMode::Completed)
    }

    /// Resolves a pending approval, optionally returning
    /// [`HostExecutionMode::Streaming`] immediately while pushing post-approval
    /// deltas into `sink`.
    fn start_resolve_approval(
        &self,
        folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        if let Some(out) = self.resolve_approval(folder_id, run_id, call_id, allow)? {
            sink.complete_with_output(Ok(out));
        }
        Ok(HostExecutionMode::Completed)
    }

    fn stop(&self, _folder_id: &str, _run_id: &str) -> Result<(), SessionPortError> {
        Ok(())
    }

    /// Optional authoritative session catalog for `folder_root` (backed by the
    /// Window process's `AgentHostHandle`). Returning `Ok(None)` falls back to
    /// `HostAgentSessionService`'s in-memory session index.
    fn list_sessions(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        Ok(None)
    }

    /// Optional authoritative run history & live state for `session_id` inside
    /// `folder_root` (including sessions/turns initiated locally on this machine).
    fn get_runs(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        Ok(None)
    }

    /// Optional pre-allocation of a real runtime `session_id` when a remote
    /// caller starts a brand-new session (`turn.session_id` is `None`).
    fn prepare_session(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        Ok(None)
    }

    /// Resolves a pending structured question on `run_id`, optionally streaming
    /// subsequent deltas into `sink`.
    fn start_resolve_question(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _run_id: &str,
        _request_id: &str,
        _answers: Vec<Vec<String>>,
        _sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        Ok(HostExecutionMode::Completed)
    }
}

/// Default host executor advertising non-shell Agent launchers present on this
/// host's `PATH`.
pub struct DefaultHostAgentExecutor;

impl HostAgentExecutor for DefaultHostAgentExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        let mut providers = Vec::new();
        for launcher in crate::agent::contract::provider_catalog::terminal_provider_ids() {
            if executable_on_path(&launcher) {
                providers.push(ProviderCapability::from_catalog(
                    &launcher,
                    &launcher,
                    Some(launcher.clone()),
                    Vec::new(),
                    Vec::new(),
                ));
            }
        }
        providers
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        let requested = ctx
            .turn
            .provider_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| {
                crate::workspace::hosts::protocol::default_agent_launcher().unwrap_or_default()
            });
        if !is_agent_launcher(requested) {
            return Err(SessionPortError::unsupported(format!(
                "Agent launcher '{requested}' is not allowed on this host."
            )));
        }
        if !executable_on_path(requested) {
            return Err(SessionPortError::unavailable(format!(
                "Agent launcher '{requested}' is not installed on this host."
            )));
        }
        Err(SessionPortError::unavailable(format!(
            "Structured execution driver for '{requested}' is not attached on this host."
        )))
    }
}

fn executable_on_path(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct FolderStore {
    sessions: HashMap<String, SessionSummary>,
    runs_by_session: HashMap<String, Vec<String>>,
    runs_by_id: HashMap<String, DurableRun>,
    runs_by_request: HashMap<String, String>,
    events_by_run: HashMap<String, Vec<RunEvent>>,
    artifact_snapshots_by_run: HashMap<String, WorkspaceArtifactSnapshot>,
    next_id: u64,
}

impl FolderStore {
    fn alloc_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }

    fn append_event(&mut self, run_id: &str, kind: RunEventKind) -> u64 {
        let seq = {
            let run = self
                .runs_by_id
                .get_mut(run_id)
                .expect("run must exist when appending event");
            run.sequence += 1;
            run.sequence
        };
        let list = self.events_by_run.entry(run_id.to_owned()).or_default();
        list.push(RunEvent {
            run_id: run_id.to_owned(),
            seq,
            kind,
        });
        if list.len() > MAX_RETAINED_EVENTS_PER_RUN {
            let excess = list.len() - MAX_RETAINED_EVENTS_PER_RUN;
            list.drain(..excess);
        }
        seq
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn notify_signal(signal: &(Mutex<u64>, Condvar)) {
    let (lock, cvar) = signal;
    let mut epoch = lock.lock().unwrap();
    *epoch = epoch.wrapping_add(1);
    cvar.notify_all();
}

fn upsert_durable_tool(tools: &mut Vec<DurableToolCall>, next: DurableToolCall) {
    if let Some(existing) = tools.iter_mut().find(|t| t.call_id == next.call_id) {
        *existing = next;
    } else {
        tools.push(next);
    }
}

fn upsert_durable_artifact(artifacts: &mut Vec<RunArtifact>, next: RunArtifact) {
    if let Some(existing) = artifacts.iter_mut().find(|a| a.id == next.id) {
        *existing = next;
    } else {
        artifacts.push(next);
    }
}

fn collect_excluded_artifact_paths(
    existing_artifacts: &[RunArtifact],
    assistant_text: &str,
    workspace_root: Option<&std::path::Path>,
) -> HashSet<String> {
    let mut excluded = extract_explicit_markdown_artifact_paths(assistant_text, workspace_root);
    for art in existing_artifacts {
        if let ArtifactSource::WorkspacePath { relative_path } = &art.source {
            excluded.insert(relative_path.clone());
        }
    }
    excluded
}

fn apply_outcome_to_store(
    store: &mut FolderStore,
    run_id: &str,
    outcome: Result<HostExecutionOutput, SessionPortError>,
    discovered_artifacts: Vec<RunArtifact>,
) -> bool {
    let Some(existing) = store.runs_by_id.get(run_id) else {
        return false;
    };
    if existing.state.is_terminal() {
        return false;
    }
    let now = now_rfc3339();
    match outcome {
        Ok(out) => {
            for tool in &out.tools {
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    upsert_durable_tool(&mut run.tools, tool.clone());
                }
                let kind = if tool.state == "waiting" || tool.state == "executing" {
                    RunEventKind::ToolStarted { tool: tool.clone() }
                } else {
                    RunEventKind::ToolCompleted { tool: tool.clone() }
                };
                store.append_event(run_id, kind);
            }
            if !out.assistant_text.is_empty() {
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    run.assistant_text.push_str(&out.assistant_text);
                }
                store.append_event(
                    run_id,
                    RunEventKind::TextDelta {
                        delta: out.assistant_text,
                    },
                );
            }
            for artifact in discovered_artifacts {
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    upsert_durable_artifact(&mut run.artifacts, artifact.clone());
                }
                store.append_event(run_id, RunEventKind::ArtifactPublished { artifact });
            }
            if let Some(run) = store.runs_by_id.get_mut(run_id) {
                run.state = out.state;
                run.error_code = out.error_code.clone();
                run.updated_at = now;
            }
            if out.state.is_terminal() {
                let mut final_snapshot = store
                    .runs_by_id
                    .get(run_id)
                    .cloned()
                    .expect("run present for terminal event");
                final_snapshot.sequence += 1;
                store.append_event(
                    run_id,
                    RunEventKind::Terminal {
                        run: Box::new(final_snapshot),
                    },
                );
            } else {
                store.append_event(
                    run_id,
                    RunEventKind::StateChanged {
                        state: out.state,
                        error_code: out.error_code,
                    },
                );
            }
        }
        Err(err) => {
            if let Some(run) = store.runs_by_id.get_mut(run_id) {
                run.state = DurableRunState::Failed;
                run.error_code = Some(format!("{:?}", err.code));
                run.updated_at = now;
            }
            let mut snapshot = store
                .runs_by_id
                .get(run_id)
                .cloned()
                .expect("run present for failed terminal event");
            snapshot.sequence += 1;
            store.append_event(
                run_id,
                RunEventKind::Terminal {
                    run: Box::new(snapshot),
                },
            );
        }
    }
    true
}

enum PollSnapshot {
    Ready(Vec<RunEvent>),
    Wait,
}

/// Per-host durable Channel 1 session service mounted onto [`super::super::ssh::HostSsh`].
pub struct HostAgentSessionService {
    executor: Arc<dyn HostAgentExecutor>,
    folders: Arc<Mutex<HashMap<String, FolderStore>>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
}

impl HostAgentSessionService {
    pub fn new(executor: Arc<dyn HostAgentExecutor>) -> Self {
        Self {
            executor,
            folders: Arc::new(Mutex::default()),
            signal: Arc::new((Mutex::new(0), Condvar::new())),
        }
    }

    pub fn with_default_executor() -> Self {
        Self::new(Arc::new(DefaultHostAgentExecutor))
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        MachineCapabilities::remote_host(self.executor.providers())
    }

    /// Wakes all in-flight `PollEvents` long-pollers (e.g. when an SSH stream closes).
    pub fn wake_waiters(&self) {
        notify_signal(&self.signal);
    }

    fn sink_for(&self, folder_id: &str, run_id: &str) -> HostRunSink {
        HostRunSink {
            folders: self.folders.clone(),
            signal: self.signal.clone(),
            folder_id: folder_id.to_owned(),
            run_id: run_id.to_owned(),
        }
    }

    fn poll_events_snapshot(
        &self,
        folder_id: &str,
        run_id: &str,
        after_seq: u64,
    ) -> Result<PollSnapshot, SessionPortError> {
        let folders = self.folders.lock().unwrap();
        let Some(store) = folders.get(folder_id) else {
            return Err(SessionPortError::not_found("Run not found."));
        };
        let Some(run) = store.runs_by_id.get(run_id) else {
            return Err(SessionPortError::not_found("Run not found."));
        };
        let retained = store.events_by_run.get(run_id);
        let earliest_seq = retained
            .and_then(|list| list.first())
            .map(|e| e.seq)
            .unwrap_or(1);
        if after_seq > run.sequence || (after_seq > 0 && after_seq + 1 < earliest_seq) {
            return Ok(PollSnapshot::Ready(vec![RunEvent {
                run_id: run_id.to_owned(),
                seq: run.sequence,
                kind: RunEventKind::Reset {
                    run: Box::new(run.clone()),
                },
            }]));
        }
        let events: Vec<RunEvent> = retained
            .map(|list| {
                list.iter()
                    .filter(|event| event.seq > after_seq)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !events.is_empty()
            || run.state.is_terminal()
            || run.state == DurableRunState::WaitingApproval
        {
            Ok(PollSnapshot::Ready(events))
        } else {
            Ok(PollSnapshot::Wait)
        }
    }

    /// Event-driven long-poll for `PollEvents`: returns immediately when new
    /// events `> after_seq` exist (or the run is terminal / waiting approval),
    /// otherwise blocks on the service [`Condvar`] until a live delta arrives,
    /// capability is revoked, the connection closes, or `timeout` elapses.
    pub fn poll_events_wait(
        &self,
        folder_id: &str,
        run_id: &str,
        after_seq: u64,
        allow: &Allow,
        cancelled: &AtomicBool,
        timeout: Duration,
    ) -> Result<Vec<RunEvent>, SessionPortError> {
        let deadline = Instant::now() + timeout;
        loop {
            let observed_epoch = *self.signal.0.lock().unwrap();
            match self.poll_events_snapshot(folder_id, run_id, after_seq)? {
                PollSnapshot::Ready(events) => return Ok(events),
                PollSnapshot::Wait => {}
            }
            if cancelled.load(Ordering::SeqCst) {
                return Ok(Vec::new());
            }
            if !allow(Capability::Agent) {
                return Err(SessionPortError::permission_denied(
                    "folder.agent capability is revoked or unavailable.",
                ));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(Vec::new());
            }
            let (lock, cvar) = &*self.signal;
            let guard = lock.lock().unwrap();
            if *guard == observed_epoch {
                let wait_for = remaining.min(LONG_POLL_SLICE);
                let _ = cvar.wait_timeout(guard, wait_for).unwrap();
            }
        }
    }

    /// Handles one typed [`AgentSessionRequest`] scoped strictly to `folder_id`.
    pub fn handle(
        &self,
        folder_id: &str,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        self.handle_with_root(folder_id, None, request)
    }

    /// Handles one typed [`AgentSessionRequest`] scoped strictly to `folder_id`
    /// with the host's authoritative `folder_root` resolved from the active grant.
    pub fn handle_with_root(
        &self,
        folder_id: &str,
        folder_root: Option<PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        match request {
            AgentSessionRequest::Capabilities => Ok(AgentSessionResponse::Capabilities {
                capabilities: self.capabilities(),
            }),
            AgentSessionRequest::ListSessions { limit } => {
                let mut merged: HashMap<String, SessionSummary> = {
                    let folders = self.folders.lock().unwrap();
                    folders
                        .get(folder_id)
                        .map(|store| store.sessions.clone())
                        .unwrap_or_default()
                };
                if let Some(live_sessions) =
                    self.executor
                        .list_sessions(folder_id, folder_root.as_deref(), limit)?
                {
                    for session in live_sessions {
                        merged
                            .entry(session.id.clone())
                            .and_modify(|existing| {
                                if session.updated_at >= existing.updated_at {
                                    if session.title.as_deref().is_some_and(|t| !t.is_empty()) {
                                        existing.title = session.title.clone();
                                    }
                                    if session.provider_id.is_some() {
                                        existing.provider_id = session.provider_id.clone();
                                    }
                                    existing.updated_at = session.updated_at.clone();
                                } else if existing.title.as_deref().is_none_or(|t| t.is_empty())
                                    && session.title.is_some()
                                {
                                    existing.title = session.title.clone();
                                }
                            })
                            .or_insert(session);
                    }
                }
                let mut sessions: Vec<SessionSummary> = merged.into_values().collect();
                sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
                if limit > 0 {
                    sessions.truncate(limit);
                }
                Ok(AgentSessionResponse::Sessions { sessions })
            }
            AgentSessionRequest::GetRuns { session_id } => {
                if let Some(live_runs) =
                    self.executor
                        .get_runs(folder_id, folder_root.as_deref(), &session_id)?
                {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders.entry(folder_id.to_owned()).or_default();
                    let mut out = Vec::with_capacity(live_runs.len());
                    let mut ids = Vec::with_capacity(live_runs.len());
                    for mut run in live_runs {
                        if let Some(existing) = store.runs_by_id.get(&run.id) {
                            if existing.sequence > run.sequence {
                                run.sequence = existing.sequence;
                            }
                            if !existing.request_id.is_empty() && run.request_id.is_empty() {
                                run.request_id = existing.request_id.clone();
                            }
                        }
                        ids.push(run.id.clone());
                        store.runs_by_id.insert(run.id.clone(), run.clone());
                        out.push(run);
                    }
                    if !ids.is_empty() {
                        store.runs_by_session.insert(session_id.clone(), ids);
                    }
                    return Ok(AgentSessionResponse::Runs { runs: out });
                }
                let folders = self.folders.lock().unwrap();
                let runs = folders
                    .get(folder_id)
                    .and_then(|store| {
                        store.runs_by_session.get(&session_id).map(|ids| {
                            ids.iter()
                                .filter_map(|id| store.runs_by_id.get(id).cloned())
                                .collect::<Vec<_>>()
                        })
                    })
                    .unwrap_or_default();
                Ok(AgentSessionResponse::Runs { runs })
            }
            AgentSessionRequest::Receipt { request_id } => {
                let folders = self.folders.lock().unwrap();
                let run = folders.get(folder_id).and_then(|store| {
                    store
                        .runs_by_request
                        .get(&request_id)
                        .and_then(|id| store.runs_by_id.get(id))
                        .cloned()
                });
                Ok(AgentSessionResponse::Receipt { run })
            }
            AgentSessionRequest::PollEvents { run_id, after_seq } => {
                let events = match self.poll_events_snapshot(folder_id, &run_id, after_seq)? {
                    PollSnapshot::Ready(events) => events,
                    PollSnapshot::Wait => Vec::new(),
                };
                Ok(AgentSessionResponse::Events { events })
            }
            AgentSessionRequest::Submit { turn } => {
                let run = self.submit_turn(folder_id, folder_root, turn)?;
                Ok(AgentSessionResponse::Run { run })
            }
            AgentSessionRequest::Control { run_id, action } => {
                let run = self.control_run(folder_id, folder_root.as_deref(), &run_id, action)?;
                Ok(AgentSessionResponse::Run { run })
            }
        }
    }

    fn submit_turn(
        &self,
        folder_id: &str,
        folder_root: Option<PathBuf>,
        turn: SubmitTurn,
    ) -> Result<DurableRun, SessionPortError> {
        let caps = self.capabilities();
        turn.validate_for(&caps)?;

        let prompt = turn.prompt_text();
        let attachments = turn
            .image_attachments()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let now = now_rfc3339();

        // Fast-path idempotency check before allocating a new runtime session.
        {
            let folders = self.folders.lock().unwrap();
            if let Some(store) = folders.get(folder_id)
                && let Some(existing_id) = store.runs_by_request.get(&turn.request_id)
                && let Some(existing) = store.runs_by_id.get(existing_id)
            {
                if existing.prompt != prompt || existing.attachments != attachments {
                    return Err(SessionPortError::conflict(
                        "Request ID already bound to a different turn payload.",
                    ));
                }
                return Ok(existing.clone());
            }
        }

        let prepared_session_id = if turn
            .session_id
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            self.executor
                .prepare_session(folder_id, folder_root.as_deref(), &turn)?
        } else {
            None
        };

        let (run_id, session_id) = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(folder_id.to_owned()).or_default();
            if let Some(existing_id) = store.runs_by_request.get(&turn.request_id)
                && let Some(existing) = store.runs_by_id.get(existing_id)
            {
                if existing.prompt != prompt || existing.attachments != attachments {
                    return Err(SessionPortError::conflict(
                        "Request ID already bound to a different turn payload.",
                    ));
                }
                return Ok(existing.clone());
            }

            let session_id = turn
                .session_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or(prepared_session_id)
                .unwrap_or_else(|| store.alloc_id("host-session"));
            let run_id = store.alloc_id("host-run");
            store
                .sessions
                .entry(session_id.clone())
                .and_modify(|s| s.updated_at = now.clone())
                .or_insert_with(|| SessionSummary {
                    id: session_id.clone(),
                    title: Some(prompt.chars().take(80).collect()),
                    provider_id: turn.provider_id.clone(),
                    updated_at: now.clone(),
                    ..SessionSummary::default()
                });
            let initial = DurableRun {
                id: run_id.clone(),
                session_id: session_id.clone(),
                request_id: turn.request_id.clone(),
                provider_id: turn.provider_id.clone(),
                prompt: prompt.clone(),
                attachments,
                state: DurableRunState::Running,
                sequence: 0,
                created_at: now.clone(),
                updated_at: now,
                ..DurableRun::default()
            };
            store
                .runs_by_request
                .insert(turn.request_id.clone(), run_id.clone());
            store
                .runs_by_session
                .entry(session_id.clone())
                .or_default()
                .push(run_id.clone());
            store.runs_by_id.insert(run_id.clone(), initial);
            (run_id, session_id)
        };

        let pre_snapshot = folder_root
            .as_deref()
            .filter(|root| root.is_dir())
            .map(WorkspaceArtifactSnapshot::capture);
        if let Some(snapshot) = pre_snapshot {
            let mut folders = self.folders.lock().unwrap();
            if let Some(store) = folders.get_mut(folder_id) {
                store
                    .artifact_snapshots_by_run
                    .insert(run_id.clone(), snapshot);
            }
        }

        let sink = self.sink_for(folder_id, &run_id);
        let ctx = HostExecutionContext {
            folder_id: folder_id.to_owned(),
            folder_root,
            run_id: run_id.clone(),
            session_id,
            turn,
        };
        if let Err(err) = self.executor.start_turn(ctx, sink.clone()) {
            sink.fail(err);
        }

        let folders = self.folders.lock().unwrap();
        Ok(folders
            .get(folder_id)
            .and_then(|store| store.runs_by_id.get(&run_id))
            .cloned()
            .expect("run present after start_turn"))
    }

    fn control_run(
        &self,
        folder_id: &str,
        folder_root: Option<&std::path::Path>,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.executor.stop(folder_id, run_id)?;
                let run = {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders
                        .get_mut(folder_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    store.artifact_snapshots_by_run.remove(run_id);
                    let run = store
                        .runs_by_id
                        .get_mut(run_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    run.stop_requested = true;
                    if run.state.is_active() {
                        run.state = DurableRunState::Stopped;
                        run.updated_at = now_rfc3339();
                        let mut snap = run.clone();
                        snap.sequence += 1;
                        store.append_event(
                            run_id,
                            RunEventKind::Terminal {
                                run: Box::new(snap),
                            },
                        );
                    }
                    store.runs_by_id.get(run_id).cloned().unwrap()
                };
                notify_signal(&self.signal);
                Ok(run)
            }
            SessionControlAction::ResolveApproval { call_id, allow, .. } => {
                {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders
                        .get_mut(folder_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    let run = store
                        .runs_by_id
                        .get_mut(run_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    if let Some(tool) = run.tools.iter_mut().find(|t| t.call_id == call_id) {
                        tool.state = if allow { "approved" } else { "rejected" }.into();
                    }
                }
                let sink = self.sink_for(folder_id, run_id);
                let mode = self
                    .executor
                    .start_resolve_approval(folder_id, run_id, &call_id, allow, sink)?;
                let run = {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders
                        .get_mut(folder_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    if mode == HostExecutionMode::Streaming
                        && let Some(run) = store.runs_by_id.get_mut(run_id)
                        && run.state == DurableRunState::WaitingApproval
                    {
                        run.state = DurableRunState::Running;
                        run.updated_at = now_rfc3339();
                        store.append_event(
                            run_id,
                            RunEventKind::StateChanged {
                                state: DurableRunState::Running,
                                error_code: None,
                            },
                        );
                    }
                    store
                        .runs_by_id
                        .get(run_id)
                        .cloned()
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?
                };
                notify_signal(&self.signal);
                Ok(run)
            }
            SessionControlAction::AnswerQuestion { request_id, answer } => self
                .resolve_question_run(
                    folder_id,
                    folder_root,
                    run_id,
                    &request_id,
                    vec![vec![answer]],
                ),
            // Another computer's host takes answers only; declining a
            // question is not forwarded yet.
            SessionControlAction::ResolveQuestion {
                request_id,
                answers,
                ..
            } => {
                let answer_rows = answers.into_iter().map(|entry| entry.answers).collect();
                self.resolve_question_run(folder_id, folder_root, run_id, &request_id, answer_rows)
            }
            SessionControlAction::SetVisibility { .. } | SessionControlAction::Takeover => {
                Err(SessionPortError::unsupported(
                    "Remote Host folders do not support Cloud team visibility or takeover.",
                ))
            }
            SessionControlAction::Steer { .. }
            | SessionControlAction::SetControls { .. }
            | SessionControlAction::Retry => {
                let folders = self.folders.lock().unwrap();
                folders
                    .get(folder_id)
                    .and_then(|s| s.runs_by_id.get(run_id))
                    .cloned()
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))
            }
        }
    }

    fn resolve_question_run(
        &self,
        folder_id: &str,
        folder_root: Option<&std::path::Path>,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
    ) -> Result<DurableRun, SessionPortError> {
        {
            let folders = self.folders.lock().unwrap();
            let exists = folders
                .get(folder_id)
                .and_then(|s| s.runs_by_id.get(run_id))
                .is_some();
            if !exists {
                return Err(SessionPortError::not_found("Run not found."));
            }
        }
        let sink = self.sink_for(folder_id, run_id);
        let mode = self.executor.start_resolve_question(
            folder_id,
            folder_root,
            run_id,
            request_id,
            answers,
            sink,
        )?;
        let run = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders
                .get_mut(folder_id)
                .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
            if let Some(run) = store.runs_by_id.get_mut(run_id) {
                let before = run.questions.len();
                run.questions.retain(|q| q.request_id != request_id);
                if run.questions.len() != before && mode == HostExecutionMode::Streaming {
                    let remaining = run.questions.clone();
                    run.updated_at = now_rfc3339();
                    store.append_event(
                        run_id,
                        RunEventKind::QuestionsUpdated {
                            questions: remaining,
                        },
                    );
                }
            }
            store
                .runs_by_id
                .get(run_id)
                .cloned()
                .ok_or_else(|| SessionPortError::not_found("Run not found."))?
        };
        notify_signal(&self.signal);
        Ok(run)
    }
}

async fn next_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let buffer = reader.fill_buf().await.ok()?;
        if buffer.is_empty() {
            return None;
        }
        match buffer.iter().position(|b| *b == b'\n') {
            Some(end) => {
                line.extend_from_slice(&buffer[..end]);
                reader.consume(end + 1);
                return (line.len() <= MAX_AGENT_SESSION_LINE_BYTES).then_some(line);
            }
            None => {
                let n = buffer.len();
                line.extend_from_slice(buffer);
                reader.consume(n);
                if line.len() > MAX_AGENT_SESSION_LINE_BYTES {
                    return None;
                }
            }
        }
    }
}

fn spawn_writer<W: AsyncWrite + Unpin + Send + 'static>(
    mut write: W,
) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        let _ = write.shutdown().await;
    });
    tx
}

/// Serves the `puppyone-agent-session` Channel 1 protocol over an SSH
/// subsystem stream until closed. Re-checks `allow(Capability::Agent)` on every
/// request and during `PollEvents` long-polls so revoking consent takes
/// immediate effect.
pub async fn serve<S>(
    stream: S,
    service: Arc<HostAgentSessionService>,
    folder: String,
    resolve_root: RootResolver,
    allow: Allow,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, write) = tokio::io::split(stream);
    let send = spawn_writer(write);
    let inflight = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut reader = BufReader::new(read);

    while let Some(raw) = next_line(&mut reader).await {
        let Ok(frame) = serde_json::from_slice::<WireRequest>(&raw) else {
            break;
        };
        let id = frame.id;
        if !allow(Capability::Agent) {
            let reply = WireResponse {
                id,
                result: None,
                error: Some(SessionPortError::permission_denied(
                    "folder.agent capability is revoked or unavailable.",
                )),
            };
            if let Ok(text) = serde_json::to_string(&reply) {
                let _ = send.send(text);
            }
            continue;
        }
        if inflight.fetch_add(1, Ordering::SeqCst) >= MAX_SESSION_REQUESTS_IN_FLIGHT {
            inflight.fetch_sub(1, Ordering::SeqCst);
            let reply = WireResponse {
                id,
                result: None,
                error: Some(SessionPortError::unavailable(
                    "Too many in-flight Agent session requests on this host.",
                )),
            };
            if let Ok(text) = serde_json::to_string(&reply) {
                let _ = send.send(text);
            }
            continue;
        }

        let service = service.clone();
        let folder = folder.clone();
        let resolve_root = resolve_root.clone();
        let allow = allow.clone();
        let cancelled = cancelled.clone();
        let send = send.clone();
        let inflight = inflight.clone();
        tokio::spawn(async move {
            let outcome = tokio::task::spawn_blocking(move || {
                if !allow(Capability::Agent) {
                    return Err(SessionPortError::permission_denied(
                        "folder.agent capability is revoked or unavailable.",
                    ));
                }
                match frame.request {
                    AgentSessionRequest::PollEvents { run_id, after_seq } => service
                        .poll_events_wait(
                            &folder,
                            &run_id,
                            after_seq,
                            &allow,
                            &cancelled,
                            LONG_POLL_TIMEOUT,
                        )
                        .map(|events| AgentSessionResponse::Events { events }),
                    other => {
                        let folder_root = resolve_root(&folder);
                        service.handle_with_root(&folder, folder_root, other)
                    }
                }
            })
            .await
            .unwrap_or_else(|_| {
                Err(SessionPortError::unavailable(
                    "Host session worker panicked.",
                ))
            });

            let reply = match outcome {
                Ok(result) => WireResponse {
                    id,
                    result: Some(result),
                    error: None,
                },
                Err(error) => WireResponse {
                    id,
                    result: None,
                    error: Some(error),
                },
            };
            if let Ok(text) = serde_json::to_string(&reply) {
                let _ = send.send(text);
            }
            inflight.fetch_sub(1, Ordering::SeqCst);
        });
    }

    cancelled.store(true, Ordering::SeqCst);
    service.wake_waiters();
}
