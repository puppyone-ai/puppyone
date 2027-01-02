//! Server-side Channel 1 daemon (`AgentSessionService`) serving the
//! `puppyone-agent-session` SSH subsystem.
//!
//! Enforces `Capability::Agent` on every request, isolates durable session/run
//! state strictly per `folder_id`, deduplicates retries by `request_id`, and
//! serves cursor-ordered (`after_seq`) events across reconnects.
mod projects;
use super::artifact_discovery::{
    PendingArtifactSnapshot, WorkspaceArtifactSnapshot, can_scan, diff_turn_artifacts,
};
use super::protocol::{
    AGENT_SESSION_PROTOCOL_VERSION, AGENT_SESSION_V2_OPS, AgentSessionRequest, AgentSessionResponse,
};
use crate::agent::contract::dto::{
    DraftReference, EntryType, ReferenceError, ReferenceKind, ReferenceStatus, RuntimeReadiness,
};
use crate::agent::contract::session_port::{
    AgentCatalogMode, AgentListing, ArtifactSource, BackgroundProcessInfo, BackgroundProcessOutput,
    BackgroundProcessState, DurableRun, DurableRunState, DurableToolCall, MachineCapabilities,
    MachineKind, ModelConnectionsRead, ProviderAccountStatus, ProviderCapability, RunArtifact,
    RunEvent, RunEventKind, SessionControlAction, SessionPortError, SessionSummary,
    StageReferenceInput, SubmitTurn, extract_explicit_markdown_artifact_paths,
};
use po_server_runtime::CapabilityCheck;
use po_server_runtime::protocol::{Capability, is_agent_launcher, relative_path};
use base64::Engine as _;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Maximum retained incremental events per run before falling back to a `Reset`
/// snapshot for severely lagging cursors.
const MAX_RETAINED_EVENTS_PER_RUN: usize = 512;

/// Maximum buffered output retained per in-memory background process (256 KiB).
const MAX_BG_OUTPUT_BYTES: usize = 256 * 1024;
/// Default read chunk size for `ReadBackgroundProcessOutput` when `max_bytes == 0`.
const DEFAULT_BG_OUTPUT_READ_BYTES: usize = 64 * 1024;
/// Maximum reference count per stage / resolve call.
const MAX_CHANNEL1_REFERENCES: usize = 32;
/// Maximum single & aggregate staged reference bytes (25 MiB).
const MAX_CHANNEL1_REFERENCE_BYTES: usize = 25 * 1024 * 1024;

/// Session metadata, when available, and the runs in that session.
pub type SessionRunHistory = (Option<SessionSummary>, Vec<DurableRun>);

/// Callback invoked when `StopBackgroundProcess` targets an in-memory managed
/// background process registered on [`AgentSessionService`].
pub type BackgroundStopCallback = Arc<dyn Fn(bool) -> Result<(), SessionPortError> + Send + Sync>;

struct EventSubscriber {
    id: String,
    folder_id: String,
    run_id: Option<String>,
    session_id: Option<String>,
    admissions_only: bool,
    tx: mpsc::UnboundedSender<RunEvent>,
}

type SubscriberMap = Arc<Mutex<Vec<EventSubscriber>>>;

fn publish_event_to_subscribers(
    subscribers: &SubscriberMap,
    folder_id: &str,
    session_id: &str,
    event: &RunEvent,
) {
    let mut subs = subscribers.lock().unwrap();
    subs.retain(|sub| {
        if sub.tx.is_closed() {
            return false;
        }
        if sub.folder_id != folder_id || sub.admissions_only {
            return true;
        }
        let matches_run = sub.run_id.as_deref().is_none_or(|rid| rid == event.run_id);
        let matches_session = sub
            .session_id
            .as_deref()
            .is_none_or(|sid| sid == session_id);
        if matches_run && matches_session {
            let _ = sub.tx.send(event.clone());
        }
        true
    });
}

/// Wake interval inside long-poll wait so mid-stream consent revocation or SSH
/// disconnect cancels promptly even while no agent deltas arrive.
use po_server_runtime::agent_session::server::LONG_POLL_SLICE;

/// Input passed to a [`ServerAgentExecutor`] for one admitted turn.
#[derive(Clone, Debug)]
pub struct ServerExecutionContext {
    pub folder_id: String,
    /// Server-resolved local folder root when the grant is active and admits
    /// `Capability::Agent`. Never supplied by the remote peer.
    pub folder_root: Option<PathBuf>,
    pub run_id: String,
    pub session_id: String,
    pub turn: SubmitTurn,
}

/// Outcome returned by a [`ServerAgentExecutor`] for a turn or approval resumption.
#[derive(Clone, Debug)]
pub struct ServerExecutionOutput {
    pub assistant_text: String,
    pub tools: Vec<DurableToolCall>,
    pub state: DurableRunState,
    pub error_code: Option<String>,
}

/// Execution mode reported by [`ServerAgentExecutor::start_turn`] and
/// [`ServerAgentExecutor::start_resolve_approval`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerExecutionMode {
    /// The executor already delivered its complete turn output synchronously
    /// into the [`ServerRunSink`] before returning.
    Completed,
    /// The executor accepted the turn and is streaming live deltas
    /// asynchronously into the [`ServerRunSink`].
    Streaming,
}

/// Thread-safe event sink owned by [`AgentSessionService`] and handed to
/// streaming [`ServerAgentExecutor`] implementations.
///
/// Every incremental delta emitted here updates the Server's authoritative
/// [`DurableRun`], appends a strictly sequenced [`RunEvent`], and immediately
/// wakes any long-polling `PollEvents` clients via the service's [`Condvar`].
#[derive(Clone)]
pub struct ServerRunSink {
    folders: Arc<Mutex<HashMap<String, FolderStore>>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
    subscribers: SubscriberMap,
    folder_id: String,
    run_id: String,
}

impl ServerRunSink {
    /// Emits one incremental Channel 1 event (`TextDelta`, `Tool*`, `StateChanged`)
    /// onto the run and wakes waiting long-pollers. Returns `false` if the run
    /// does not exist or is already terminal.
    pub fn emit(&self, kind: RunEventKind) -> bool {
        match kind {
            RunEventKind::Terminal { run } => {
                return self.finish_with_reason(run.state, run.error_code, run.error_message);
            }
            RunEventKind::StateChanged {
                state,
                error_code,
                error_message,
            } if state.is_terminal() => {
                return self.finish_with_reason(state, error_code, error_message);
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
                    run.append_reply(delta);
                }
                RunEventKind::ToolStarted { tool }
                | RunEventKind::ToolUpdated { tool }
                | RunEventKind::ToolCompleted { tool } => {
                    // An older provider frame can arrive after a successful RPC.
                    // A distinct request still gets through, even in the same turn.
                    if tool.state == "waiting" {
                        if store
                            .retired_approvals
                            .get(&self.run_id)
                            .is_some_and(|ids| ids.contains(&tool.call_id))
                        {
                            return false;
                        }
                    } else if run
                        .tools
                        .iter()
                        .any(|old| old.call_id == tool.call_id && old.state == "waiting")
                    {
                        store
                            .retired_approvals
                            .entry(self.run_id.clone())
                            .or_default()
                            .insert(tool.call_id.clone());
                    }
                    upsert_durable_tool(&mut run.tools, tool.clone());
                }
                RunEventKind::QuestionsUpdated { questions } => {
                    run.questions = questions.clone();
                }
                RunEventKind::ArtifactPublished { artifact } => {
                    upsert_durable_artifact(&mut run.artifacts, artifact.clone());
                }
                RunEventKind::StateChanged {
                    state,
                    error_code,
                    error_message,
                } => {
                    run.state = *state;
                    run.error_code = error_code.clone();
                    run.error_message = error_message.clone();
                }
                RunEventKind::Reset { .. } | RunEventKind::Terminal { .. } => unreachable!(),
            }
            run.updated_at = now;
            let (event, session_id) = store.append_event(&self.run_id, kind);
            publish_event_to_subscribers(&self.subscribers, &self.folder_id, &session_id, &event);
            true
        };
        if emitted {
            notify_signal(&self.signal);
        }
        emitted
    }

    /// Send changed non-tool records and message boundaries together using
    /// the existing snapshot event. Older readers ignore the additive fields.
    pub(crate) fn update_display(
        &self,
        activities: Option<Vec<crate::agent::contract::session_port::DurableActivity>>,
        completed_bytes: Option<usize>,
    ) {
        use crate::agent::contract::session_port::ReplyPhase;
        let mut folders = self.folders.lock().unwrap();
        let Some(store) = folders.get_mut(&self.folder_id) else {
            return;
        };
        let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
            return;
        };
        if run.state.is_terminal() {
            return;
        }
        let mut changed = false;
        if let Some(records) = activities
            && records != run.activities
        {
            run.activities = records;
            changed = true;
        }
        if completed_bytes == Some(run.assistant_text.len())
            && run.reply_phase != Some(ReplyPhase::Completed)
        {
            run.reply_phase = Some(ReplyPhase::Completed);
            changed = true;
        }
        if !changed {
            return;
        }
        let mut snapshot = Box::new(run.clone());
        snapshot.sequence += 1;
        let (event, session) =
            store.append_event(&self.run_id, RunEventKind::Reset { run: snapshot });
        publish_event_to_subscribers(&self.subscribers, &self.folder_id, &session, &event);
        drop(folders);
        notify_signal(&self.signal);
    }

    /// A native permission without a matching activity left the pending set.
    /// Drop only the placeholder: do not invent a grant or a tool result.
    pub(crate) fn retire_approvals(&self, ids: &[String]) {
        let mut folders = self.folders.lock().unwrap();
        let Some(store) = folders.get_mut(&self.folder_id) else {
            return;
        };
        let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
            return;
        };
        if run.state.is_terminal() {
            return;
        }
        let before = run.tools.len();
        run.tools
            .retain(|tool| tool.state != "waiting" || !ids.contains(&tool.call_id));
        if run.tools.len() == before {
            return;
        }
        store
            .retired_approvals
            .entry(self.run_id.clone())
            .or_default()
            .extend(ids.iter().cloned());
        run.updated_at = now_rfc3339();
        let mut snapshot = Box::new(run.clone());
        snapshot.sequence += 1;
        let (event, session) =
            store.append_event(&self.run_id, RunEventKind::Reset { run: snapshot });
        publish_event_to_subscribers(&self.subscribers, &self.folder_id, &session, &event);
        drop(folders);
        notify_signal(&self.signal);
    }

    /// Transitions the run to a terminal state, appends a `Terminal` event,
    /// and wakes waiting long-pollers. Returns `false` if already terminal.
    pub fn finish(&self, state: DurableRunState, error_code: Option<String>) -> bool {
        self.finish_with_reason(state, error_code, None)
    }

    /// [`finish`](Self::finish) with why the run failed, in words
    /// ([`DurableRun::error_message`]). A failed run is also noted in this
    /// computer's log, so its reason outlives the chat.
    pub fn finish_with_reason(
        &self,
        state: DurableRunState,
        error_code: Option<String>,
        error_message: Option<String>,
    ) -> bool {
        let error_message = error_message
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        if !state.is_terminal() {
            return self.emit(RunEventKind::StateChanged {
                state,
                error_code,
                error_message,
            });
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
                let before = before.wait();
                let after = WorkspaceArtifactSnapshot::capture(before.root());
                diff_turn_artifacts(&before, &after, &self.run_id, &excluded)
            })
            .unwrap_or_default();

        let now = now_rfc3339();
        let mut failed_run = None;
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
                let (event, session_id) =
                    store.append_event(&self.run_id, RunEventKind::ArtifactPublished { artifact });
                publish_event_to_subscribers(
                    &self.subscribers,
                    &self.folder_id,
                    &session_id,
                    &event,
                );
            }
            let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
                return false;
            };
            run.state = state;
            run.error_code = error_code;
            run.error_message = error_message;
            run.updated_at = now;
            if state == DurableRunState::Failed {
                failed_run = Some(run.clone());
            }
            let mut snapshot = run.clone();
            snapshot.sequence += 1;
            let (event, session_id) = store.append_event(
                &self.run_id,
                RunEventKind::Terminal {
                    run: Box::new(snapshot),
                },
            );
            publish_event_to_subscribers(&self.subscribers, &self.folder_id, &session_id, &event);
            true
        };
        // Written after the lock: a slow disk never holds up readers.
        if let Some(run) = failed_run {
            note_failed_run(&run);
        }
        if finished {
            notify_signal(&self.signal);
        }
        finished
    }

    /// Marks the run as `Failed` with the error's code and its words, and
    /// wakes waiters.
    pub fn fail(&self, err: SessionPortError) -> bool {
        self.finish_with_reason(
            DurableRunState::Failed,
            Some(format!("{:?}", err.code)),
            Some(err.message),
        )
    }

    /// Applies a complete synchronous [`ServerExecutionOutput`] (or error) atomically
    /// and wakes waiters.
    pub fn complete_with_output(&self, outcome: Result<ServerExecutionOutput, SessionPortError>) {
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
                let before = before.wait();
                let after = WorkspaceArtifactSnapshot::capture(before.root());
                diff_turn_artifacts(&before, &after, &self.run_id, &excluded)
            })
            .unwrap_or_default();

        let (updated, failed_run) = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(self.folder_id.clone()).or_default();
            let published = apply_outcome_to_store(store, &self.run_id, outcome, discovered);
            for (session_id, event) in &published {
                publish_event_to_subscribers(&self.subscribers, &self.folder_id, session_id, event);
            }
            let failed_run = published.iter().find_map(|(_, event)| match &event.kind {
                RunEventKind::Terminal { run } if run.state == DurableRunState::Failed => {
                    Some(run.clone())
                }
                _ => None,
            });
            (!published.is_empty(), failed_run)
        };
        if let Some(run) = failed_run {
            note_failed_run(&run);
        }
        if updated {
            notify_signal(&self.signal);
        }
    }

    pub(crate) fn is_queued(&self) -> bool {
        self.folders
            .lock()
            .unwrap()
            .get(&self.folder_id)
            .and_then(|store| store.runs_by_id.get(&self.run_id))
            .is_some_and(|run| run.state == DurableRunState::Queued)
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

/// Pluggable server-side runtime executor driven by [`AgentSessionService`].
///
/// Production uses [`DefaultAgentExecutor`] (or `RuntimeAgentExecutor`
/// injected by the desktop composition root) for non-blocking streaming;
/// synchronous unit tests can implement [`Self::execute`] and rely on the
/// default [`Self::start_turn`] bridge.
pub trait ServerAgentExecutor: Send + Sync {
    /// Release this guest's root after dispatching interrupts for its turns.
    fn release_guest_root(&self, _root: &std::path::Path) {}

    /// Only called for a run already verified in the serving owner's scope.
    fn bind_control_root(
        &self,
        _root: &std::path::Path,
        _run: &str,
    ) -> Result<(), SessionPortError> {
        Ok(())
    }

    /// The executor's engine finds each turn's new artifacts itself (and
    /// reports them as artifact activities), so Channel 1 does not walk the
    /// workspace for them too.
    fn projects_artifacts(&self) -> bool {
        false
    }

    fn providers(&self) -> Vec<ProviderCapability>;

    fn agent_catalog(
        &self,
        _mode: AgentCatalogMode,
        _refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        Ok(AgentCatalog {
            providers: self.providers(),
            listings: None,
        })
    }

    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        None
    }

    /// One runtime's provider (none when it cannot run here) and its
    /// readiness, inspecting only that runtime; `refresh` rereads it past
    /// any cache. The default picks it out of [`Self::providers`].
    fn runtime_capabilities(
        &self,
        runtime_id: &str,
        _refresh: bool,
    ) -> Result<(Vec<ProviderCapability>, Option<RuntimeReadiness>), SessionPortError> {
        Ok((
            self.providers()
                .into_iter()
                .filter(|provider| provider.id == runtime_id)
                .collect(),
            None,
        ))
    }

    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError>;
    fn resolve_approval(
        &self,
        _folder_id: &str,
        _run_id: &str,
        _call_id: &str,
        _allow: bool,
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
        Ok(None)
    }

    /// Starts a turn, optionally returning [`ServerExecutionMode::Streaming`]
    /// immediately while pushing incremental deltas into `sink`.
    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let outcome = self.execute(ctx);
        sink.complete_with_output(outcome);
        Ok(ServerExecutionMode::Completed)
    }

    /// Resolves a pending approval, optionally returning
    /// [`ServerExecutionMode::Streaming`] immediately while pushing post-approval
    /// deltas into `sink`.
    fn start_resolve_approval(
        &self,
        folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        if let Some(out) = self.resolve_approval(folder_id, run_id, call_id, allow)? {
            sink.complete_with_output(Ok(out));
        }
        Ok(ServerExecutionMode::Completed)
    }

    /// Resolves a pending approval with optional provider decision hint
    /// (`"acceptForSession"`, `"cancel"`, etc.). Defaults to [`Self::start_resolve_approval`].
    fn start_resolve_approval_with_decision(
        &self,
        folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        _decision: Option<&str>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_approval(folder_id, run_id, call_id, allow, sink)
    }

    /// Request interruption. Only the executor that observes the outcome
    /// may complete the run via the sink, including synchronous executors.
    fn stop(
        &self,
        _folder_id: &str,
        _run_id: &str,
        _sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        Err(SessionPortError::unsupported(
            "This executor cannot interrupt a run.",
        ))
    }

    /// Delivers a mid-turn steering prompt onto an active run.
    fn steer_turn(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _run_id: &str,
        _prompt: &str,
        _sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        Ok(ServerExecutionMode::Completed)
    }

    /// Optional authoritative session catalog for `folder_root` (backed by the
    /// Server's `AgentEngineHandle`). Returning `Ok(None)` falls back to
    /// `AgentSessionService`'s in-memory session index.
    fn list_sessions(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        Ok(None)
    }

    /// A record-owning executor must resolve the actual runtime or fail.
    /// `None` uses this service's in-memory binding (standalone executors).
    fn session_runtime(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
    ) -> Result<Option<String>, SessionPortError> {
        Ok(None)
    }

    /// Optional authoritative run history & live state for `session_id` inside
    /// `folder_root` (including sessions/turns initiated locally on this machine).
    fn get_runs(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
    ) -> Result<Option<SessionRunHistory>, SessionPortError> {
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
        _sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        Ok(ServerExecutionMode::Completed)
    }

    /// Resolves or declines a pending structured question on `run_id`.
    /// Defaults to [`Self::start_resolve_question`].
    #[allow(clippy::too_many_arguments)]
    fn start_resolve_question_with_rejection(
        &self,
        folder_id: &str,
        folder_root: Option<&std::path::Path>,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        _rejected: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_question(folder_id, folder_root, run_id, request_id, answers, sink)
    }

    // --- Channel 1 v2 extensions ---

    /// Authoritative session listing supporting `include_archived`.
    /// Defaults to [`Self::list_sessions`] for existing executors.
    fn list_sessions_with_options(
        &self,
        folder_id: &str,
        folder_root: Option<&std::path::Path>,
        limit: usize,
        _include_archived: bool,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        self.list_sessions(folder_id, folder_root, limit)
    }

    fn fork_session(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
        _message_id: Option<&str>,
    ) -> Result<Option<SessionSummary>, SessionPortError> {
        Ok(None)
    }

    fn rename_session(
        &self,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
        _title: &str,
    ) -> Result<String, SessionPortError> {
        Err(SessionPortError::unsupported(
            "This Server cannot rename chats.",
        ))
    }

    fn archive_session(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
        _archived: bool,
        _archive_native: bool,
    ) -> Result<Option<bool>, SessionPortError> {
        Ok(None)
    }

    fn delete_session(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
        _delete_native: bool,
    ) -> Result<Option<(bool, bool)>, SessionPortError> {
        Ok(None)
    }

    fn compact_session(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: &str,
    ) -> Result<Option<bool>, SessionPortError> {
        Ok(None)
    }

    fn stage_references(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _epoch: &str,
        _files: Vec<StageReferenceInput>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        Ok(None)
    }

    fn revoke_references(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _tokens: Vec<String>,
    ) -> Result<Option<usize>, SessionPortError> {
        Ok(None)
    }

    fn resolve_workspace_references(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _paths: Vec<String>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        Ok(None)
    }

    fn list_model_connections(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _refresh: bool,
    ) -> Result<Option<ModelConnectionsRead>, SessionPortError> {
        Ok(None)
    }

    fn read_account(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _runtime_id: Option<&str>,
        _refresh: bool,
    ) -> Result<Option<ProviderAccountStatus>, SessionPortError> {
        Ok(None)
    }

    fn list_background_processes(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _session_id: Option<&str>,
    ) -> Result<Option<Vec<BackgroundProcessInfo>>, SessionPortError> {
        Ok(None)
    }

    fn read_background_process_output(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _process_id: &str,
        _offset: u64,
        _max_bytes: usize,
    ) -> Result<Option<BackgroundProcessOutput>, SessionPortError> {
        Ok(None)
    }

    fn stop_background_process(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        _process_id: &str,
        _force: bool,
    ) -> Result<Option<BackgroundProcessInfo>, SessionPortError> {
        Ok(None)
    }
}

/// Default Server executor advertising non-shell Agent launchers present on this
/// computer's `PATH`.
pub struct DefaultAgentExecutor;

impl ServerAgentExecutor for DefaultAgentExecutor {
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

    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        let requested = ctx
            .turn
            .provider_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| {
                po_server_runtime::protocol::default_agent_launcher().unwrap_or_default()
            });
        if !is_agent_launcher(requested) {
            return Err(SessionPortError::unsupported(format!(
                "Agent launcher '{requested}' is not allowed on this computer."
            )));
        }
        if !executable_on_path(requested) {
            return Err(SessionPortError::unavailable(format!(
                "Agent launcher '{requested}' is not installed on this computer."
            )));
        }
        Err(SessionPortError::unavailable(format!(
            "Structured execution driver for '{requested}' is not attached on this computer."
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

struct BackgroundProcessEntry {
    info: BackgroundProcessInfo,
    output: Vec<u8>,
    base_offset: u64,
    on_stop: Option<BackgroundStopCallback>,
}

impl BackgroundProcessEntry {
    fn append_output(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        self.output.extend_from_slice(chunk);
        if self.output.len() > MAX_BG_OUTPUT_BYTES {
            let excess = self.output.len() - MAX_BG_OUTPUT_BYTES;
            self.output.drain(..excess);
            self.base_offset = self.base_offset.saturating_add(excess as u64);
        }
        self.info.updated_at = Some(now_rfc3339());
    }

    fn read_output(&self, offset: u64, max_bytes: usize) -> BackgroundProcessOutput {
        let limit = if max_bytes == 0 {
            DEFAULT_BG_OUTPUT_READ_BYTES
        } else {
            max_bytes.min(MAX_BG_OUTPUT_BYTES)
        };
        let truncated = offset < self.base_offset;
        let effective_offset = offset.max(self.base_offset);
        let start = (effective_offset - self.base_offset) as usize;
        if start >= self.output.len() {
            return BackgroundProcessOutput {
                process_id: self.info.id.clone(),
                output: String::new(),
                next_offset: self.base_offset + self.output.len() as u64,
                truncated,
                state: self.info.state,
                exit_code: self.info.exit_code,
            };
        }
        let end = (start + limit).min(self.output.len());
        let slice = &self.output[start..end];
        BackgroundProcessOutput {
            process_id: self.info.id.clone(),
            output: String::from_utf8_lossy(slice).into_owned(),
            next_offset: self.base_offset + end as u64,
            truncated,
            state: self.info.state,
            exit_code: self.info.exit_code,
        }
    }
}

#[derive(Default)]
struct FolderStore {
    // Only a submission on the corresponding remote grant can be interrupted
    // when that grant is withdrawn. Reads and replayed receipts never qualify.
    remote_origins: HashMap<String, String>,
    admissions: HashMap<String, std::sync::Weak<Mutex<()>>>,
    sessions: HashMap<String, SessionSummary>,
    runs_by_session: HashMap<String, Vec<String>>,
    runs_by_id: HashMap<String, DurableRun>,
    runs_by_request: HashMap<String, String>,
    intents: HashMap<String, blake3::Hash>,
    // Different windows mint independent decision IDs for the same tool call.
    approval_claims: HashSet<(String, String)>,
    // Only for the lifetime of the active run, separate from in-flight claims.
    retired_approvals: HashMap<String, HashSet<String>>,
    preparing: HashMap<String, std::sync::Weak<Mutex<()>>>,
    events_by_run: HashMap<String, Vec<RunEvent>>,
    artifact_snapshots_by_run: HashMap<String, PendingArtifactSnapshot>,
    staged_refs_by_token: HashMap<String, DraftReference>,
    bg_processes: HashMap<String, BackgroundProcessEntry>,
    next_id: u64,
}

impl FolderStore {
    fn alloc_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }

    fn append_event(&mut self, run_id: &str, kind: RunEventKind) -> (RunEvent, String) {
        if matches!(kind, RunEventKind::Terminal { .. }) {
            self.approval_claims.retain(|(id, _)| id != run_id);
            self.retired_approvals.remove(run_id);
            self.remote_origins.remove(run_id);
        }
        let (seq, session_id) = {
            let run = self
                .runs_by_id
                .get_mut(run_id)
                .expect("run must exist when appending event");
            run.sequence += 1;
            (run.sequence, run.session_id.clone())
        };
        let event = RunEvent {
            run_id: run_id.to_owned(),
            seq,
            kind,
        };
        let list = self.events_by_run.entry(run_id.to_owned()).or_default();
        list.push(event.clone());
        if list.len() > MAX_RETAINED_EVENTS_PER_RUN {
            let excess = list.len() - MAX_RETAINED_EVENTS_PER_RUN;
            list.drain(..excess);
        }
        (event, session_id)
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

/// Notes a failed run in this computer's log: the chat shows its reason, and
/// the log keeps it for whoever looks into it later.
fn note_failed_run(run: &DurableRun) {
    crate::platform::diagnostics::warn(
        "[host] run failed",
        serde_json::json!({
            "run": run.id,
            "session": run.session_id,
            "agent": run.provider_id,
            "code": run.error_code,
            "reason": run.error_message,
        }),
    );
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
    outcome: Result<ServerExecutionOutput, SessionPortError>,
    discovered_artifacts: Vec<RunArtifact>,
) -> Vec<(String, RunEvent)> {
    let Some(existing) = store.runs_by_id.get(run_id) else {
        return Vec::new();
    };
    if existing.state.is_terminal() {
        return Vec::new();
    }
    let now = now_rfc3339();
    let mut published = Vec::new();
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
                let (event, session_id) = store.append_event(run_id, kind);
                published.push((session_id, event));
            }
            if !out.assistant_text.is_empty() {
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    run.assistant_text.push_str(&out.assistant_text);
                }
                let (event, session_id) = store.append_event(
                    run_id,
                    RunEventKind::TextDelta {
                        delta: out.assistant_text,
                    },
                );
                published.push((session_id, event));
            }
            for artifact in discovered_artifacts {
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    upsert_durable_artifact(&mut run.artifacts, artifact.clone());
                }
                let (event, session_id) =
                    store.append_event(run_id, RunEventKind::ArtifactPublished { artifact });
                published.push((session_id, event));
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
                let (event, session_id) = store.append_event(
                    run_id,
                    RunEventKind::Terminal {
                        run: Box::new(final_snapshot),
                    },
                );
                published.push((session_id, event));
            } else {
                let (event, session_id) = store.append_event(
                    run_id,
                    RunEventKind::StateChanged {
                        state: out.state,
                        error_code: out.error_code,
                        error_message: None,
                    },
                );
                published.push((session_id, event));
            }
        }
        Err(err) => {
            if let Some(run) = store.runs_by_id.get_mut(run_id) {
                run.state = DurableRunState::Failed;
                run.error_code = Some(format!("{:?}", err.code));
                run.error_message = Some(err.message.clone()).filter(|m| !m.trim().is_empty());
                run.updated_at = now;
            }
            let mut snapshot = store
                .runs_by_id
                .get(run_id)
                .cloned()
                .expect("run present for failed terminal event");
            snapshot.sequence += 1;
            let (event, session_id) = store.append_event(
                run_id,
                RunEventKind::Terminal {
                    run: Box::new(snapshot),
                },
            );
            published.push((session_id, event));
        }
    }
    published
}

enum PollSnapshot {
    Ready(Vec<RunEvent>),
    Wait,
}

/// Listings distinguish missing, signed-out and runnable runtimes.
/// Older and fixture executors can supply just the ready providers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentCatalog {
    pub providers: Vec<ProviderCapability>,
    pub listings: Option<Vec<AgentListing>>,
}

/// Per-Server durable Channel 1 session service mounted onto [`super::super::ssh::ServerSsh`]
/// and [`super::local_socket::LocalChannel1Server`].
pub struct AgentSessionService {
    executor: Arc<dyn ServerAgentExecutor>,
    machine_kind: MachineKind,
    folders: Arc<Mutex<HashMap<String, FolderStore>>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
    subscribers: SubscriberMap,
    next_sub_id: Arc<AtomicU64>,
    paired: bool,
    remote_roots: Mutex<HashMap<String, HashSet<PathBuf>>>,
    directory: projects::DirectoryAccess,
}

impl AgentSessionService {
    pub fn new(executor: Arc<dyn ServerAgentExecutor>) -> Self {
        Self::with_machine_kind(executor, MachineKind::RemoteComputer)
    }

    /// Constructs a local-computer Channel 1 service advertising
    /// [`MachineKind::Local`] capabilities (steering, staged references,
    /// model connections, and confirm-while-running close policy).
    pub fn new_local(executor: Arc<dyn ServerAgentExecutor>) -> Self {
        Self::with_machine_kind(executor, MachineKind::Local)
    }

    pub fn with_machine_kind(
        executor: Arc<dyn ServerAgentExecutor>,
        machine_kind: MachineKind,
    ) -> Self {
        Self {
            executor,
            machine_kind,
            folders: Arc::new(Mutex::default()),
            signal: Arc::new((Mutex::new(0), Condvar::new())),
            subscribers: Arc::default(),
            next_sub_id: Arc::new(AtomicU64::new(1)),
            paired: false,
            remote_roots: Mutex::default(),
            directory: projects::DirectoryAccess::Disabled,
        }
    }

    /// A headless guest retains its exact-grant history, never the owner's store.
    pub(crate) fn new_guest(executor: Arc<dyn ServerAgentExecutor>) -> Self {
        Self {
            directory: projects::DirectoryAccess::Folder,
            ..Self::new(executor)
        }
    }

    pub(crate) fn paired_owners(
        local: Arc<dyn ServerAgentExecutor>,
        remote: Arc<dyn ServerAgentExecutor>,
    ) -> (Self, Self) {
        let mut local = Self::new_local(local);
        local.paired = true;
        let remote = Self {
            paired: true,
            folders: local.folders.clone(),
            subscribers: local.subscribers.clone(),
            next_sub_id: local.next_sub_id.clone(),
            signal: local.signal.clone(),
            ..Self::new(remote)
        };
        (local, remote)
    }

    // Local path and a remote grant are different addresses of one workspace.
    // Never derive the shared key from a client-supplied folder or session ID.
    fn owner_scope(root: Option<&std::path::Path>) -> Result<String, SessionPortError> {
        let root = root
            .filter(|p| p.is_absolute())
            .and_then(|p| crate::platform::paths::canonical_user_path(p).ok())
            .filter(|p| p.is_dir())
            .ok_or_else(|| {
                SessionPortError::permission_denied("The chat folder is no longer available.")
            })?;
        let path = root
            .to_str()
            .ok_or_else(|| SessionPortError::invalid_input("Invalid workspace path."))?;
        Ok(format!("chat:{path}"))
    }

    // Order initial attachment, receipt allocation and StartTurn for this chat.
    // Drop at admission, not at terminal: controls never take this gate, and
    // the engine's existing bounded queue owns the actual execution order.
    fn admission(&self, scope: &str, sid: &str) -> Arc<Mutex<()>> {
        let mut folders = self.folders.lock().unwrap();
        let gates = &mut folders.entry(scope.to_owned()).or_default().admissions;
        gates.retain(|_, gate| gate.strong_count() != 0);
        let slot = gates.entry(sid.to_owned()).or_default();
        slot.upgrade().unwrap_or_else(|| {
            let gate = Arc::new(Mutex::new(()));
            *slot = Arc::downgrade(&gate);
            gate
        })
    }

    pub fn with_default_executor() -> Self {
        Self::new(Arc::new(DefaultAgentExecutor))
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        self.machine_capabilities(self.executor.providers())
    }

    fn machine_capabilities(&self, providers: Vec<ProviderCapability>) -> MachineCapabilities {
        let mut caps = match self.machine_kind {
            MachineKind::Local => {
                let mut caps = MachineCapabilities::local(providers, true, true);
                caps.supports_model_connections = true;
                caps.attachments.staging = true;
                caps
            }
            MachineKind::Cloud => MachineCapabilities::cloud_computer(providers),
            MachineKind::RemoteComputer => {
                let mut caps = MachineCapabilities::remote_computer(providers);
                caps.supports_steer = true;
                caps.supports_questions = true;
                caps
            }
        };
        caps.supports_queue = self.paired;
        caps.protocol_version = AGENT_SESSION_PROTOCOL_VERSION;
        caps.supported_ops = AGENT_SESSION_V2_OPS
            .iter()
            .map(|op| (*op).to_owned())
            .collect();
        if !matches!(self.directory, projects::DirectoryAccess::Disabled) {
            caps.supported_ops.push("project_directory".into());
            if self.machine_kind == MachineKind::Local {
                caps.supported_ops.push("local_directory".into());
                caps.supported_ops.push("chat_computer".into());
                caps.supported_ops.push("chat_computers".into());
                caps.supported_ops.push("chat_directory".into());
            }
        }
        caps
    }

    /// Wakes all in-flight `PollEvents` long-pollers (e.g. when an SSH stream closes).
    pub fn wake_waiters(&self) {
        notify_signal(&self.signal);
    }

    fn sink_for(&self, folder_id: &str, run_id: &str) -> ServerRunSink {
        ServerRunSink {
            folders: self.folders.clone(),
            signal: self.signal.clone(),
            subscribers: self.subscribers.clone(),
            folder_id: folder_id.to_owned(),
            run_id: run_id.to_owned(),
        }
    }

    /// Registers a managed background process scoped to `folder_id` so Channel 1
    /// clients can inspect its status, tail output, and request termination.
    pub fn register_background_process(
        &self,
        folder_id: &str,
        info: BackgroundProcessInfo,
        on_stop: Option<BackgroundStopCallback>,
    ) {
        let mut folders = self.folders.lock().unwrap();
        let store = folders.entry(folder_id.to_owned()).or_default();
        store.bg_processes.insert(
            info.id.clone(),
            BackgroundProcessEntry {
                info,
                output: Vec::new(),
                base_offset: 0,
                on_stop,
            },
        );
    }

    /// Appends incremental output to a registered background process.
    pub fn append_background_process_output(
        &self,
        folder_id: &str,
        process_id: &str,
        chunk: &str,
    ) -> bool {
        let mut folders = self.folders.lock().unwrap();
        let Some(entry) = folders
            .get_mut(folder_id)
            .and_then(|store| store.bg_processes.get_mut(process_id))
        else {
            return false;
        };
        entry.append_output(chunk.as_bytes());
        true
    }

    /// Marks a registered background process as terminated with optional exit code.
    pub fn finish_background_process(
        &self,
        folder_id: &str,
        process_id: &str,
        state: BackgroundProcessState,
        exit_code: Option<i32>,
    ) -> bool {
        let mut folders = self.folders.lock().unwrap();
        let Some(entry) = folders
            .get_mut(folder_id)
            .and_then(|store| store.bg_processes.get_mut(process_id))
        else {
            return false;
        };
        entry.info.state = state;
        entry.info.exit_code = exit_code;
        entry.info.updated_at = Some(now_rfc3339());
        true
    }

    /// Registers a live push event subscriber atomically with initial catch-up
    /// replay (`folders` lock acquired before `subscribers` lock to prevent races).
    pub fn subscribe_events(
        &self,
        folder_id: &str,
        run_id: Option<String>,
        session_id: Option<String>,
        after_seq: u64,
    ) -> Result<(String, Vec<RunEvent>, mpsc::UnboundedReceiver<RunEvent>), SessionPortError> {
        self.subscribe(folder_id, run_id, session_id, after_seq, false)
    }

    fn subscribe(
        &self,
        folder_id: &str,
        run_id: Option<String>,
        session_id: Option<String>,
        after_seq: u64,
        admissions_only: bool,
    ) -> Result<(String, Vec<RunEvent>, mpsc::UnboundedReceiver<RunEvent>), SessionPortError> {
        if admissions_only && (run_id.is_some() || session_id.as_deref().is_none_or(str::is_empty))
        {
            return Err(SessionPortError::invalid_input("Choose a chat to follow."));
        }
        let folders = self.folders.lock().unwrap();
        let mut catch_up = Vec::new();
        if !admissions_only && let Some(store) = folders.get(folder_id) {
            if let Some(rid) = run_id.as_deref() {
                if let Some(run) = store.runs_by_id.get(rid) {
                    let retained = store.events_by_run.get(rid);
                    let earliest_seq = retained
                        .and_then(|list| list.first())
                        .map(|e| e.seq)
                        .unwrap_or(1);
                    if after_seq > run.sequence || (after_seq > 0 && after_seq + 1 < earliest_seq) {
                        catch_up.push(RunEvent {
                            run_id: rid.to_owned(),
                            seq: run.sequence,
                            kind: RunEventKind::Reset {
                                run: Box::new(run.clone()),
                            },
                        });
                    } else if let Some(list) = retained {
                        catch_up.extend(list.iter().filter(|e| e.seq > after_seq).cloned());
                    }
                }
            } else if let Some(sid) = session_id.as_deref() {
                if let Some(run_ids) = store.runs_by_session.get(sid) {
                    for rid in run_ids {
                        if let Some(list) = store.events_by_run.get(rid) {
                            catch_up.extend(list.iter().filter(|e| e.seq > after_seq).cloned());
                        }
                    }
                }
            } else {
                for (rid, run) in &store.runs_by_id {
                    if run.state.is_active()
                        && let Some(list) = store.events_by_run.get(rid)
                    {
                        catch_up.extend(list.iter().filter(|e| e.seq > after_seq).cloned());
                    }
                }
            }
        }
        let sub_id = format!("sub-{}", self.next_sub_id.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = mpsc::unbounded_channel();
        self.subscribers.lock().unwrap().push(EventSubscriber {
            id: sub_id.clone(),
            folder_id: folder_id.to_owned(),
            run_id,
            session_id,
            admissions_only,
            tx,
        });
        Ok((sub_id, catch_up, rx))
    }

    /// Removes an active push event subscription. Returns `true` if found.
    pub fn unsubscribe_events(&self, subscription_id: &str) -> bool {
        let mut subs = self.subscribers.lock().unwrap();
        let before = subs.len();
        subs.retain(|sub| sub.id != subscription_id);
        subs.len() != before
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
        allow: &CapabilityCheck,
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
    /// with the Server's authoritative `folder_root` resolved from the active grant.
    pub fn handle_with_root(
        &self,
        folder_id: &str,
        folder_root: Option<PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        let channel_folder = folder_id;
        let scope;
        let folder_id = if self.paired {
            scope = match &request {
                AgentSessionRequest::ListSessions { .. }
                | AgentSessionRequest::GetRuns { .. }
                | AgentSessionRequest::Receipt { .. }
                | AgentSessionRequest::PollEvents { .. }
                | AgentSessionRequest::ChatComputer { .. }
                | AgentSessionRequest::ChatComputers { .. }
                | AgentSessionRequest::Submit { .. }
                | AgentSessionRequest::Control { .. }
                | AgentSessionRequest::ForkSession { .. }
                | AgentSessionRequest::RenameSession { .. }
                | AgentSessionRequest::ArchiveSession { .. }
                | AgentSessionRequest::DeleteSession { .. }
                | AgentSessionRequest::CompactSession { .. } => {
                    Self::owner_scope(folder_root.as_deref())?
                }
                // Never alias staged references, background processes or accounts.
                _ => format!("endpoint:{:?}:{folder_id}", self.machine_kind),
            };
            scope.as_str()
        } else {
            folder_id
        };
        match request {
            AgentSessionRequest::ProjectDirectory {
                edits,
                offset,
                revision,
            } => self.project_page(
                channel_folder,
                folder_root.as_deref(),
                edits,
                offset,
                revision,
            ),
            AgentSessionRequest::ChatComputers { session_id, update } => {
                use crate::agent::storage::chat_record_store::ComputerEdit;
                let gate = self.admission(folder_id, &session_id);
                let _guard = gate.lock().unwrap();
                let selections = self.chat_computer(
                    folder_id,
                    &session_id,
                    update.map_or(ComputerEdit::Read, ComputerEdit::Replace),
                )?;
                Ok(AgentSessionResponse::ChatComputers { selections })
            }
            AgentSessionRequest::ChatComputer { session_id, remove } => {
                use crate::agent::contract::session_port::ChatComputerUpdate;
                use crate::agent::storage::chat_record_store::ComputerEdit;
                let gate = self.admission(folder_id, &session_id);
                let _guard = gate.lock().unwrap();
                let mut list = self.chat_computer(
                    folder_id,
                    &session_id,
                    remove.map_or(ComputerEdit::Read, |old| {
                        ComputerEdit::Replace(ChatComputerUpdate {
                            expected: vec![old],
                            next: vec![],
                        })
                    }),
                )?;
                if list.len() > 1 {
                    return Err(SessionPortError::conflict(
                        "Update the app to manage multiple computers.",
                    ));
                }
                Ok(AgentSessionResponse::ChatComputer {
                    selection: list.pop(),
                })
            }
            AgentSessionRequest::LocalDirectory { edits, after } => {
                self.local_directory(edits, after)
            }
            AgentSessionRequest::Capabilities {
                runtime_id: None,
                refresh,
                catalog,
            } => {
                let result = self
                    .executor
                    .agent_catalog(catalog.unwrap_or(AgentCatalogMode::Detailed), refresh)?;
                let mut capabilities = self.machine_capabilities(result.providers);
                if catalog.is_some() {
                    capabilities.agent_list = result.listings;
                }
                Ok(AgentSessionResponse::Capabilities { capabilities })
            }
            AgentSessionRequest::Capabilities {
                runtime_id: Some(runtime_id),
                refresh,
                ..
            } => {
                if runtime_id.trim().is_empty() || runtime_id.len() > 128 {
                    return Err(SessionPortError::invalid_input("Invalid runtime id."));
                }
                let (providers, readiness) =
                    self.executor.runtime_capabilities(&runtime_id, refresh)?;
                let mut capabilities = self.machine_capabilities(providers);
                capabilities.runtime_readiness = readiness.map(Box::new);
                Ok(AgentSessionResponse::Capabilities { capabilities })
            }
            AgentSessionRequest::ListSessions {
                limit,
                include_archived,
            } => Ok(AgentSessionResponse::Sessions {
                sessions: self.workspace_sessions(
                    folder_id,
                    folder_root.as_deref(),
                    limit,
                    include_archived,
                )?,
            }),
            AgentSessionRequest::GetRuns { session_id } => {
                let admission = self.admission(folder_id, &session_id);
                let _guard = admission.lock().unwrap();
                if let Some((header, live_runs)) =
                    self.executor
                        .get_runs(folder_id, folder_root.as_deref(), &session_id)?
                {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders.entry(folder_id.to_owned()).or_default();
                    let session = header.or_else(|| store.sessions.get(&session_id).cloned());
                    let mut out = Vec::with_capacity(live_runs.len());
                    let mut positions = HashMap::with_capacity(live_runs.len());
                    // Channel 1 owns the cursor of submitted runs. Native
                    // history has a different sequence and may lag the feed.
                    for mut run in live_runs {
                        // A custom executor may expose session-local native IDs.
                        // Never restore a different session's cached data or controls.
                        if run.session_id != session_id
                            || store
                                .runs_by_id
                                .get(&run.id)
                                .is_some_and(|old| old.session_id != run.session_id)
                        {
                            return Err(SessionPortError::conflict(
                                "Run ID reused across sessions.",
                            ));
                        }
                        if let Some(existing) = store.runs_by_id.get(&run.id) {
                            if existing.state.is_terminal()
                                || store.intents.contains_key(&existing.request_id)
                            {
                                run = existing.clone();
                            } else {
                                run.stop_requested |= existing.stop_requested;
                                run.sequence = run.sequence.max(existing.sequence);
                            }
                        }
                        positions.insert(run.id.clone(), out.len());
                        store.runs_by_id.insert(run.id.clone(), run.clone());
                        out.push(run);
                    }
                    // Preserve native chronology (including external turns).
                    // Requests without native turns, e.g. cancelled queue entries,
                    // stay before their next known successor, not at the tail.
                    if let Some(previous) = store.runs_by_session.get(&session_id) {
                        let mut slot = out.len();
                        for id in previous.iter().rev() {
                            if let Some(&index) = positions.get(id) {
                                slot = index;
                            } else if let Some(run) = store.runs_by_id.get(id)
                                && store.runs_by_request.get(&run.request_id) == Some(id)
                            {
                                out.insert(slot, run.clone());
                            }
                        }
                    }
                    if !out.is_empty() {
                        store.runs_by_session.insert(
                            session_id.clone(),
                            out.iter().map(|r| r.id.clone()).collect(),
                        );
                    }
                    return Ok(AgentSessionResponse::Runs { session, runs: out });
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
                let session = folders
                    .get(folder_id)
                    .and_then(|store| store.sessions.get(&session_id))
                    .cloned();
                Ok(AgentSessionResponse::Runs { session, runs })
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
                let run = self.submit_turn(folder_id, channel_folder, folder_root, turn)?;
                Ok(AgentSessionResponse::Run { run })
            }
            AgentSessionRequest::Control { run_id, action } => {
                if self.paired {
                    // A peer's push can precede the first read on this channel.
                    // Establish the requesting driver's verified root and current
                    // instance; never execute a control as the other window.
                    let known = self
                        .folders
                        .lock()
                        .unwrap()
                        .get(folder_id)
                        .is_some_and(|store| store.runs_by_id.contains_key(&run_id));
                    if known && let Some(root) = folder_root.as_deref() {
                        self.executor.bind_control_root(root, &run_id)?;
                    }
                }
                let run = self.control_run(folder_id, folder_root.as_deref(), &run_id, action)?;
                Ok(AgentSessionResponse::Run { run })
            }
            AgentSessionRequest::ForkSession {
                session_id,
                message_id,
            } => {
                if session_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "session_id is required to fork a session.",
                    ));
                }
                if let Some(session) = self.executor.fork_session(
                    folder_id,
                    folder_root.as_deref(),
                    &session_id,
                    message_id.as_deref(),
                )? {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders.entry(folder_id.to_owned()).or_default();
                    store.sessions.insert(session.id.clone(), session.clone());
                    return Ok(AgentSessionResponse::Session { session });
                }
                let now = now_rfc3339();
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Session not found."))?;
                let base = store
                    .sessions
                    .get(&session_id)
                    .cloned()
                    .ok_or_else(|| SessionPortError::not_found("Session not found."))?;
                let fork_id = store.alloc_id("host-session");
                let base_title = base
                    .title
                    .as_deref()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or(&session_id);
                let forked = SessionSummary {
                    id: fork_id.clone(),
                    title: Some(format!("{base_title} (fork)")),
                    provider_id: base.provider_id.clone(),
                    updated_at: now.clone(),
                    archived: false,
                    ..SessionSummary::default()
                };
                let source_run_ids = store
                    .runs_by_session
                    .get(&session_id)
                    .cloned()
                    .unwrap_or_default();
                let mut forked_run_ids = Vec::new();
                for source_rid in source_run_ids {
                    if let Some(source_run) = store.runs_by_id.get(&source_rid).cloned() {
                        let new_rid = store.alloc_id("host-run");
                        let mut cloned = source_run;
                        cloned.id = new_rid.clone();
                        cloned.session_id = fork_id.clone();
                        cloned.request_id.clear();
                        cloned.updated_at = now.clone();
                        store.runs_by_id.insert(new_rid.clone(), cloned);
                        forked_run_ids.push(new_rid);
                        if message_id.as_deref() == Some(source_rid.as_str()) {
                            break;
                        }
                    }
                }
                store
                    .runs_by_session
                    .insert(fork_id.clone(), forked_run_ids);
                store.sessions.insert(fork_id, forked.clone());
                Ok(AgentSessionResponse::Session { session: forked })
            }
            AgentSessionRequest::RenameSession { session_id, title } => {
                if session_id.trim().is_empty() || title.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "A chat and title are required.",
                    ));
                }
                let admission = self.admission(folder_id, &session_id);
                let _guard = admission.lock().unwrap();
                let title =
                    self.executor
                        .rename_session(folder_root.as_deref(), &session_id, &title)?;
                let mut folders = self.folders.lock().unwrap();
                let store = folders.entry(folder_id.to_owned()).or_default();
                let session = SessionSummary {
                    id: session_id.clone(),
                    title: Some(title),
                    ..Default::default()
                };
                if let Some(row) = store.sessions.get_mut(&session_id) {
                    row.title = session.title.clone();
                }
                Ok(AgentSessionResponse::Session { session })
            }
            AgentSessionRequest::ArchiveSession {
                session_id,
                archived,
                archive_native,
            } => {
                if session_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "session_id is required to archive a session.",
                    ));
                }
                if let Some(result_archived) = self.executor.archive_session(
                    folder_id,
                    folder_root.as_deref(),
                    &session_id,
                    archived,
                    archive_native,
                )? {
                    let mut folders = self.folders.lock().unwrap();
                    if let Some(store) = folders.get_mut(folder_id)
                        && let Some(summary) = store.sessions.get_mut(&session_id)
                    {
                        summary.archived = result_archived;
                        summary.updated_at = now_rfc3339();
                    }
                    return Ok(AgentSessionResponse::SessionArchived {
                        session_id,
                        archived: result_archived,
                    });
                }
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Session not found."))?;
                let summary = store
                    .sessions
                    .get_mut(&session_id)
                    .ok_or_else(|| SessionPortError::not_found("Session not found."))?;
                summary.archived = archived;
                summary.updated_at = now_rfc3339();
                Ok(AgentSessionResponse::SessionArchived {
                    session_id,
                    archived,
                })
            }
            AgentSessionRequest::DeleteSession {
                session_id,
                delete_native,
            } => {
                if session_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "session_id is required to delete a session.",
                    ));
                }
                let exec_result = self.executor.delete_session(
                    folder_id,
                    folder_root.as_deref(),
                    &session_id,
                    delete_native,
                )?;
                let removed_local = {
                    let mut folders = self.folders.lock().unwrap();
                    if let Some(store) = folders.get_mut(folder_id) {
                        let existed = store.sessions.remove(&session_id).is_some();
                        if let Some(run_ids) = store.runs_by_session.remove(&session_id) {
                            for rid in run_ids {
                                store.approval_claims.retain(|(id, _)| id != &rid);
                                store.retired_approvals.remove(&rid);
                                if let Some(run) = store.runs_by_id.remove(&rid)
                                    && !run.request_id.is_empty()
                                {
                                    store.runs_by_request.remove(&run.request_id);
                                    store.intents.remove(&run.request_id);
                                }
                                store.events_by_run.remove(&rid);
                                store.artifact_snapshots_by_run.remove(&rid);
                            }
                        }
                        existed
                    } else {
                        false
                    }
                };
                let (deleted, native_deleted) = exec_result.unwrap_or((removed_local, false));
                Ok(AgentSessionResponse::SessionDeleted {
                    session_id,
                    deleted,
                    native_deleted,
                })
            }
            AgentSessionRequest::CompactSession { session_id } => {
                if session_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "session_id is required to compact a session.",
                    ));
                }
                if let Some(compacted) =
                    self.executor
                        .compact_session(folder_id, folder_root.as_deref(), &session_id)?
                {
                    return Ok(AgentSessionResponse::SessionCompacted {
                        session_id,
                        compacted,
                    });
                }
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Session not found."))?;
                if !store.sessions.contains_key(&session_id) {
                    return Err(SessionPortError::not_found("Session not found."));
                }
                if let Some(run_ids) = store.runs_by_session.get(&session_id).cloned() {
                    for rid in run_ids {
                        let is_terminal = store
                            .runs_by_id
                            .get(&rid)
                            .is_some_and(|r| r.state.is_terminal());
                        if is_terminal
                            && let Some(events) = store.events_by_run.get_mut(&rid)
                            && events.len() > 1
                        {
                            let last = events.pop().unwrap();
                            events.clear();
                            events.push(last);
                        }
                    }
                }
                if let Some(summary) = store.sessions.get_mut(&session_id) {
                    summary.updated_at = now_rfc3339();
                }
                Ok(AgentSessionResponse::SessionCompacted {
                    session_id,
                    compacted: true,
                })
            }
            AgentSessionRequest::StageReferences { epoch, files } => {
                if files.len() > MAX_CHANNEL1_REFERENCES {
                    return Err(SessionPortError::payload_too_large(format!(
                        "Cannot stage more than {MAX_CHANNEL1_REFERENCES} references at once."
                    )));
                }
                if let Some(references) = self.executor.stage_references(
                    folder_id,
                    folder_root.as_deref(),
                    &epoch,
                    files.clone(),
                )? {
                    return Ok(AgentSessionResponse::References { references });
                }
                let mut total_bytes = 0usize;
                let mut prepared: Vec<(String, Option<String>, u64)> =
                    Vec::with_capacity(files.len());
                for item in files {
                    let display_name = if !item.name.trim().is_empty() {
                        item.name.clone()
                    } else if let Some(path) = item.path.as_deref() {
                        std::path::Path::new(path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("attachment")
                            .to_owned()
                    } else {
                        "attachment".to_owned()
                    };
                    let mime = (!item.mime_type.trim().is_empty()).then_some(item.mime_type);
                    let byte_len = if let Some(b64) = item.data_base64.as_deref() {
                        let decoded = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|err| {
                                SessionPortError::invalid_input(format!(
                                    "Invalid base64 attachment payload: {err}"
                                ))
                            })?;
                        decoded.len()
                    } else if let Some(raw_path) = item.path.as_deref() {
                        let root = folder_root.as_deref().ok_or_else(|| {
                            SessionPortError::permission_denied(
                                "Folder root is unavailable for staging paths on the Server.",
                            )
                        })?;
                        let rel = relative_path(raw_path, false).map_err(|_| {
                            SessionPortError::invalid_input(format!(
                                "Staged path '{raw_path}' escapes the granted workspace root."
                            ))
                        })?;
                        let canonical_root = crate::platform::paths::canonical_user_path(root)
                            .map_err(|err| {
                                SessionPortError::unavailable(format!(
                                    "Cannot canonicalize folder root: {err}"
                                ))
                            })?;
                        let canonical_target =
                            crate::platform::paths::canonical_user_path(&canonical_root.join(&rel))
                                .map_err(|_| {
                                    SessionPortError::not_found(format!(
                                        "Staged file '{rel}' does not exist."
                                    ))
                                })?;
                        if !canonical_target.starts_with(&canonical_root) {
                            return Err(SessionPortError::invalid_input(format!(
                                "Staged path '{raw_path}' escapes the granted workspace root."
                            )));
                        }
                        let meta = std::fs::metadata(&canonical_target).map_err(|err| {
                            SessionPortError::unavailable(format!(
                                "Cannot inspect staged file: {err}"
                            ))
                        })?;
                        meta.len() as usize
                    } else {
                        return Err(SessionPortError::invalid_input(
                            "StageReferenceInput must include either dataBase64 or path.",
                        ));
                    };
                    total_bytes = total_bytes.saturating_add(byte_len);
                    if total_bytes > MAX_CHANNEL1_REFERENCE_BYTES {
                        return Err(SessionPortError::payload_too_large(
                            "Staged references exceed maximum byte limit.",
                        ));
                    }
                    prepared.push((display_name, mime, byte_len as u64));
                }
                let mut folders = self.folders.lock().unwrap();
                let store = folders.entry(folder_id.to_owned()).or_default();
                let mut references = Vec::with_capacity(prepared.len());
                for (display_name, mime_type, byte_size) in prepared {
                    let id = store.alloc_id("ref");
                    let token = store.alloc_id("stage-token");
                    let draft = DraftReference {
                        id,
                        kind: ReferenceKind::StagedAttachment,
                        status: ReferenceStatus::Ready,
                        display_name,
                        mime: mime_type,
                        size: Some(byte_size as f64),
                        token: Some(token.clone()),
                        ..DraftReference::default()
                    };
                    store.staged_refs_by_token.insert(token, draft.clone());
                    references.push(draft);
                }
                Ok(AgentSessionResponse::References { references })
            }
            AgentSessionRequest::RevokeReferences { tokens } => {
                let exec_revoked = self.executor.revoke_references(
                    folder_id,
                    folder_root.as_deref(),
                    tokens.clone(),
                )?;
                let local_revoked = {
                    let mut folders = self.folders.lock().unwrap();
                    if let Some(store) = folders.get_mut(folder_id) {
                        tokens
                            .iter()
                            .filter(|t| store.staged_refs_by_token.remove(*t).is_some())
                            .count()
                    } else {
                        0
                    }
                };
                let revoked_count = exec_revoked
                    .map(|n| n.max(local_revoked))
                    .unwrap_or(local_revoked);
                Ok(AgentSessionResponse::Revoked { revoked_count })
            }
            AgentSessionRequest::ResolveWorkspaceReferences { paths } => {
                if paths.len() > MAX_CHANNEL1_REFERENCES {
                    return Err(SessionPortError::payload_too_large(format!(
                        "Cannot resolve more than {MAX_CHANNEL1_REFERENCES} workspace references at once."
                    )));
                }
                let mut normalized = Vec::with_capacity(paths.len());
                for raw in &paths {
                    let rel = relative_path(raw, false).map_err(|_| {
                        SessionPortError::invalid_input(format!(
                            "Workspace reference path '{raw}' is invalid or escapes the workspace."
                        ))
                    })?;
                    normalized.push(rel);
                }
                if let Some(references) = self.executor.resolve_workspace_references(
                    folder_id,
                    folder_root.as_deref(),
                    normalized.clone(),
                )? {
                    return Ok(AgentSessionResponse::References { references });
                }
                let root = folder_root.as_deref().ok_or_else(|| {
                    SessionPortError::permission_denied(
                        "Folder root is unavailable for workspace reference resolution.",
                    )
                })?;
                let canonical_root =
                    crate::platform::paths::canonical_user_path(root).map_err(|err| {
                        SessionPortError::unavailable(format!(
                            "Cannot canonicalize folder root: {err}"
                        ))
                    })?;
                let mut references = Vec::with_capacity(normalized.len());
                for (idx, rel) in normalized.into_iter().enumerate() {
                    let candidate = canonical_root.join(&rel);
                    let display_name = std::path::Path::new(&rel)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&rel)
                        .to_owned();
                    if !candidate.exists() {
                        references.push(DraftReference {
                            id: format!("ws-ref-{}", idx + 1),
                            kind: ReferenceKind::WorkspaceEntry,
                            status: ReferenceStatus::Error,
                            display_name,
                            relative_path: Some(rel),
                            error: Some(ReferenceError::new(
                                "NOT_FOUND",
                                "File or folder does not exist.",
                            )),
                            ..DraftReference::default()
                        });
                        continue;
                    }
                    let canonical_target = crate::platform::paths::canonical_user_path(&candidate)
                        .map_err(|err| {
                            SessionPortError::invalid_input(format!(
                                "Cannot resolve workspace reference '{rel}': {err}"
                            ))
                        })?;
                    if !canonical_target.starts_with(&canonical_root) {
                        return Err(SessionPortError::invalid_input(format!(
                            "Workspace reference '{rel}' points outside the granted workspace."
                        )));
                    }
                    let meta = std::fs::metadata(&canonical_target).map_err(|err| {
                        SessionPortError::unavailable(format!(
                            "Cannot read metadata for '{rel}': {err}"
                        ))
                    })?;
                    let is_dir = meta.is_dir();
                    references.push(DraftReference {
                        id: format!("ws-ref-{}", idx + 1),
                        kind: ReferenceKind::WorkspaceEntry,
                        status: ReferenceStatus::Ready,
                        display_name,
                        relative_path: Some(rel),
                        entry_type: Some(if is_dir {
                            EntryType::Directory
                        } else {
                            EntryType::File
                        }),
                        size: (!is_dir).then_some(meta.len() as f64),
                        ..DraftReference::default()
                    });
                }
                Ok(AgentSessionResponse::References { references })
            }
            AgentSessionRequest::ListModelConnections { refresh } => {
                let snapshot = self
                    .executor
                    .list_model_connections(folder_id, folder_root.as_deref(), refresh)?
                    .unwrap_or_default();
                Ok(AgentSessionResponse::ModelConnections { snapshot })
            }
            AgentSessionRequest::ReadAccount {
                runtime_id,
                refresh,
            } => {
                let status = self
                    .executor
                    .read_account(
                        folder_id,
                        folder_root.as_deref(),
                        runtime_id.as_deref(),
                        refresh,
                    )?
                    .unwrap_or(ProviderAccountStatus {
                        runtime_id,
                        ..ProviderAccountStatus::default()
                    });
                Ok(AgentSessionResponse::Account { status })
            }
            AgentSessionRequest::ListBackgroundProcesses { session_id } => {
                let mut by_id: HashMap<String, BackgroundProcessInfo> = HashMap::new();
                if let Some(exec_procs) = self.executor.list_background_processes(
                    folder_id,
                    folder_root.as_deref(),
                    session_id.as_deref(),
                )? {
                    for proc_info in exec_procs {
                        by_id.insert(proc_info.id.clone(), proc_info);
                    }
                }
                {
                    let folders = self.folders.lock().unwrap();
                    if let Some(store) = folders.get(folder_id) {
                        for entry in store.bg_processes.values() {
                            if let Some(expected_sid) = session_id.as_deref()
                                && entry.info.session_id.as_deref() != Some(expected_sid)
                            {
                                continue;
                            }
                            by_id
                                .entry(entry.info.id.clone())
                                .or_insert_with(|| entry.info.clone());
                        }
                    }
                }
                let mut processes: Vec<BackgroundProcessInfo> = by_id.into_values().collect();
                processes.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(a.id.cmp(&b.id)));
                Ok(AgentSessionResponse::BackgroundProcesses { processes })
            }
            AgentSessionRequest::ReadBackgroundProcessOutput {
                process_id,
                offset,
                max_bytes,
            } => {
                if process_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "process_id is required to read background process output.",
                    ));
                }
                if let Some(output) = self.executor.read_background_process_output(
                    folder_id,
                    folder_root.as_deref(),
                    &process_id,
                    offset,
                    max_bytes,
                )? {
                    return Ok(AgentSessionResponse::BackgroundProcessOutput { output });
                }
                let folders = self.folders.lock().unwrap();
                let entry = folders
                    .get(folder_id)
                    .and_then(|store| store.bg_processes.get(&process_id))
                    .ok_or_else(|| SessionPortError::not_found("Background process not found."))?;
                let output = entry.read_output(offset, max_bytes);
                Ok(AgentSessionResponse::BackgroundProcessOutput { output })
            }
            AgentSessionRequest::StopBackgroundProcess { process_id, force } => {
                if process_id.trim().is_empty() {
                    return Err(SessionPortError::invalid_input(
                        "process_id is required to stop a background process.",
                    ));
                }
                if let Some(process) = self.executor.stop_background_process(
                    folder_id,
                    folder_root.as_deref(),
                    &process_id,
                    force,
                )? {
                    let mut folders = self.folders.lock().unwrap();
                    if let Some(entry) = folders
                        .get_mut(folder_id)
                        .and_then(|store| store.bg_processes.get_mut(&process_id))
                    {
                        entry.info = process.clone();
                    }
                    return Ok(AgentSessionResponse::BackgroundProcess { process });
                }
                let callback = {
                    let folders = self.folders.lock().unwrap();
                    let entry = folders
                        .get(folder_id)
                        .and_then(|store| store.bg_processes.get(&process_id))
                        .ok_or_else(|| {
                            SessionPortError::not_found("Background process not found.")
                        })?;
                    entry.on_stop.clone()
                };
                if let Some(cb) = callback {
                    cb(force)?;
                }
                let process = {
                    let mut folders = self.folders.lock().unwrap();
                    let entry = folders
                        .get_mut(folder_id)
                        .and_then(|store| store.bg_processes.get_mut(&process_id))
                        .ok_or_else(|| {
                            SessionPortError::not_found("Background process not found.")
                        })?;
                    entry.info.state = BackgroundProcessState::Killed;
                    entry.info.updated_at = Some(now_rfc3339());
                    entry.info.clone()
                };
                Ok(AgentSessionResponse::BackgroundProcess { process })
            }
            AgentSessionRequest::SubscribeEvents { .. }
            | AgentSessionRequest::UnsubscribeEvents { .. } => Err(SessionPortError::unsupported(
                "Event subscriptions require a multiplexed Channel 1 stream.",
            )),
        }
    }

    fn submit_turn(
        &self,
        folder_id: &str,
        channel_folder: &str,
        folder_root: Option<PathBuf>,
        mut turn: SubmitTurn,
    ) -> Result<DurableRun, SessionPortError> {
        // Validation needs the machine's transport limits. Discovery and
        // account checks for other products must never gate this operation.
        turn.validate_for(&self.machine_capabilities(Vec::new()))?;
        fn fingerprint(turn: &SubmitTurn) -> Result<blake3::Hash, SessionPortError> {
            let mut hasher = blake3::Hasher::new();
            serde_json::to_writer(&mut hasher, turn)
                .map_err(|_| SessionPortError::invalid_input("Invalid turn payload."))?;
            Ok(hasher.finalize())
        }
        let intent = fingerprint(&turn)?;

        // Only contenders for the very same request wait on session creation.
        // Never hold the folder store lock while calling into the engine.
        let gate = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(folder_id.to_owned()).or_default();
            store.preparing.retain(|_, weak| weak.strong_count() > 0);
            let slot = store.preparing.entry(turn.request_id.clone()).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let gate = Arc::new(Mutex::new(()));
                *slot = Arc::downgrade(&gate);
                gate
            })
        };
        let reservation = gate.lock().unwrap();
        {
            let folders = self.folders.lock().unwrap();
            if let Some(store) = folders.get(folder_id)
                && let Some(existing_id) = store.runs_by_request.get(&turn.request_id)
                && let Some(existing) = store.runs_by_id.get(existing_id)
            {
                // A first submit can acquire a session ID at the Server.
                // On replay only that exact ID can stand in for the omission.
                let original = store.intents.get(&turn.request_id);
                if original != Some(&intent)
                    && turn.session_id.as_deref() == Some(&existing.session_id)
                {
                    turn.session_id = None;
                    if original == Some(&fingerprint(&turn)?) {
                        return Ok(existing.clone());
                    }
                }
                if original != Some(&intent) {
                    return Err(SessionPortError::conflict(
                        "Request ID already bound to a different turn payload.",
                    ));
                }
                return Ok(existing.clone());
            }
        }

        let admission = turn
            .session_id
            .as_deref()
            .map(|sid| self.admission(folder_id, sid));
        let _guard = admission.as_ref().map(|gate| gate.lock().unwrap());
        // Fingerprint the complete request for replay, then strip the local
        // selection before even preparing a provider session.
        let mut computers = Vec::new();
        let mut count = 0;
        for part in &mut turn.parts {
            if let crate::agent::contract::session_port::InputPart::Computer(reference) = part {
                count += 1;
                if let Some(intent) = reference.intent.take() {
                    computers.push(*intent);
                }
            }
        }
        if !computers.is_empty() || count > 1 {
            self.project_store(None)?;
            if count != computers.len()
                || computers.iter().any(|i| {
                    i.selection.commands.is_empty() || (!i.explicit && turn.session_id.is_none())
                })
            {
                return Err(SessionPortError::conflict(
                    "Select authorized computers in this chat.",
                ));
            }
        }
        let prompt = turn.prompt_text();
        let attachments = turn.image_attachments().into_iter().cloned().collect();
        let now = now_rfc3339();
        // Resolve *after* receipt lookup (a replay is not a new execution),
        // but before admitting a run or staging any work. A supplied Agent
        // on a continuation is an assertion, never a routing instruction.
        let prepared_session_id = if let Some(sid) = turn.session_id.as_deref() {
            if sid.trim().is_empty() {
                return Err(SessionPortError::invalid_input("Invalid chat ID."));
            }
            let runtime =
                match self
                    .executor
                    .session_runtime(folder_id, folder_root.as_deref(), sid)?
                {
                    Some(runtime) => runtime,
                    None => self
                        .folders
                        .lock()
                        .unwrap()
                        .get(folder_id)
                        .and_then(|store| store.sessions.get(sid))
                        .ok_or_else(|| SessionPortError::not_found("Unknown chat in this folder."))?
                        .provider_id
                        .clone()
                        .ok_or_else(|| {
                            SessionPortError::conflict("The chat has no Agent binding.")
                        })?,
                };
            if runtime.trim().is_empty()
                || turn.provider_id.as_ref().is_some_and(|id| id != &runtime)
            {
                return Err(SessionPortError::conflict(
                    "This chat is bound to another Agent.",
                ));
            }
            turn.provider_id = Some(runtime);
            None
        } else {
            self.executor
                .prepare_session(folder_id, folder_root.as_deref(), &turn)?
        };

        let (session_id, waiting) = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(folder_id.to_owned()).or_default();
            let session_id = turn
                .session_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or(prepared_session_id)
                .unwrap_or_else(|| store.alloc_id("host-session"));
            if let Some(runtime) = store
                .sessions
                .get(&session_id)
                .and_then(|s| s.provider_id.as_ref())
                && turn.provider_id.as_ref() != Some(runtime)
            {
                return Err(SessionPortError::conflict(
                    "This chat is bound to another Agent.",
                ));
            }
            // Don't briefly steal an active turn's Stop/approval target while
            // the start RPC is in flight. Core remains the final queue arbiter.
            let mut waiting = false;
            if self.paired
                && let Some(previous) = store.runs_by_session.get(&session_id)
            {
                use crate::agent::application::turn::agent_turn_queue::MAX_QUEUED_TURNS;
                let mut queued = 0;
                for run in previous.iter().filter_map(|id| store.runs_by_id.get(id)) {
                    waiting |= run.state.is_active();
                    queued += usize::from(run.state == DurableRunState::Queued);
                }
                if queued >= MAX_QUEUED_TURNS {
                    return Err(SessionPortError::conflict(
                        "The chat queue is full. Wait for a message to finish or cancel one.",
                    ));
                }
            }
            (session_id, waiting)
        };
        // Serialize with remove and other submissions for this session. Never
        // wait for SQLite while holding the global folders lock.
        if turn.computers().any(|reference| reference.directory) {
            use crate::agent::storage::chat_record_store::ComputerEdit;
            if waiting
                || !self
                    .chat_computer(folder_id, &session_id, ComputerEdit::Read)?
                    .is_empty()
            {
                return Err(SessionPortError::conflict(
                    "The chat computer scope changed.",
                ));
            }
        }
        if !computers.is_empty() {
            use crate::agent::contract::session_port::ChatComputerUpdate;
            use crate::agent::storage::chat_record_store::ComputerEdit;
            if waiting {
                return Err(SessionPortError::conflict(
                    "Wait for the current turn to finish.",
                ));
            }
            let current = self.chat_computer(folder_id, &session_id, ComputerEdit::Read)?;
            if computers.iter().all(|i| i.explicit) {
                // Initial launch or legacy single-device picker. Once a set
                // exists, only an independent compare-and-swap can change it.
                let next = computers
                    .into_iter()
                    .map(|i| i.selection)
                    .collect::<Vec<_>>();
                if current != next {
                    if !current.is_empty() {
                        return Err(SessionPortError::conflict("The chat computers changed."));
                    }
                    self.chat_computer(
                        folder_id,
                        &session_id,
                        ComputerEdit::Replace(ChatComputerUpdate {
                            expected: current,
                            next,
                        }),
                    )?;
                }
            } else if computers
                .iter()
                .any(|i| i.explicit || !current.contains(&i.selection))
            {
                return Err(SessionPortError::conflict(
                    "The chat computers changed. Select them again.",
                ));
            }
        }
        let run_id = {
            let mut folders = self.folders.lock().unwrap();
            let store = folders.entry(folder_id.to_owned()).or_default();
            // Driver bindings span folders and clients can reconnect after restart.
            let run_id = format!("host-run-{}", uuid::Uuid::new_v4());
            store.intents.insert(turn.request_id.clone(), intent);
            store
                .sessions
                .entry(session_id.clone())
                .and_modify(|s| s.updated_at = now.clone())
                .or_insert_with(|| SessionSummary {
                    id: session_id.clone(),
                    title: crate::agent::contract::display_state::clean_provisional_title(&prompt),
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
                state: if waiting {
                    DurableRunState::Queued
                } else {
                    DurableRunState::Running
                },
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
            if self.machine_kind == MachineKind::RemoteComputer {
                store
                    .remote_origins
                    .insert(run_id.clone(), channel_folder.to_owned());
            }
            // The snapshot and registration use the same lock order. A watcher
            // can see this run twice across catch-up, never zero times.
            self.subscribers.lock().unwrap().retain(|sub| {
                if sub.admissions_only
                    && sub.folder_id == folder_id
                    && sub.session_id.as_ref() == Some(&session_id)
                {
                    return sub
                        .tx
                        .send(RunEvent {
                            run_id: run_id.clone(),
                            seq: 0,
                            kind: RunEventKind::Reset {
                                run: Box::new(initial.clone()),
                            },
                        })
                        .is_ok();
                }
                !sub.tx.is_closed()
            });
            store.runs_by_id.insert(run_id.clone(), initial);
            run_id
        };

        drop(reservation);
        // One walk per turn, never before the receipt: an engine that finds
        // its turns' artifacts itself is not walked here at all; for any
        // other executor the walk runs on its own thread and the turn's end
        // waits for it. The home folder and personal libraries are never
        // walked (`can_scan`).
        let pre_snapshot = folder_root
            .as_deref()
            .filter(|_| !self.executor.projects_artifacts())
            .filter(|root| can_scan(root))
            .map(PendingArtifactSnapshot::start);
        if let Some(snapshot) = pre_snapshot {
            let mut folders = self.folders.lock().unwrap();
            if let Some(store) = folders.get_mut(folder_id) {
                store
                    .artifact_snapshots_by_run
                    .insert(run_id.clone(), snapshot);
            }
        }

        let sink = self.sink_for(folder_id, &run_id);
        let ctx = ServerExecutionContext {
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
                {
                    let mut folders = self.folders.lock().unwrap();
                    let run = folders
                        .get_mut(folder_id)
                        .and_then(|store| store.runs_by_id.get_mut(run_id))
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    if run.state.is_terminal() || run.stop_requested {
                        return Ok(run.clone());
                    }
                    run.stop_requested = true;
                }
                let result =
                    self.executor
                        .stop(folder_id, run_id, self.sink_for(folder_id, run_id));
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                let run = store
                    .runs_by_id
                    .get_mut(run_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                // A native terminal may have won the race with the RPC.
                if run.state.is_terminal() {
                    return Ok(run.clone());
                }
                if let Err(error) = result {
                    if error.code != crate::agent::contract::session_port::SessionPortErrorCode::OutcomeUnknown {
                        run.stop_requested = false;
                        return Err(error);
                    }
                    run.error_code = Some("interrupt_outcome_unknown".into());
                }
                run.updated_at = now_rfc3339();
                let mut snapshot = run.clone();
                snapshot.sequence += 1;
                let (event, session_id) = store.append_event(
                    run_id,
                    RunEventKind::Reset {
                        run: Box::new(snapshot.clone()),
                    },
                );
                publish_event_to_subscribers(&self.subscribers, folder_id, &session_id, &event);
                drop(folders);
                notify_signal(&self.signal);
                Ok(snapshot)
            }
            SessionControlAction::ResolveApproval {
                call_id,
                allow,
                decision,
                ..
            } => {
                {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders
                        .get_mut(folder_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    let run = store
                        .runs_by_id
                        .get_mut(run_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    let waiting = run
                        .tools
                        .iter()
                        .any(|tool| tool.call_id == call_id && tool.state == "waiting");
                    if !run.accepts_answers()
                        || !waiting
                        || !store
                            .approval_claims
                            .insert((run_id.to_owned(), call_id.clone()))
                    {
                        return Err(SessionPortError::conflict(
                            "This approval is no longer pending.",
                        ));
                    }
                }
                // Reserve under the store lock, but never call into the executor
                // with that lock held: the sink can publish events synchronously.
                let sink = self.sink_for(folder_id, run_id);
                let result = self.executor.start_resolve_approval_with_decision(
                    folder_id,
                    run_id,
                    &call_id,
                    allow,
                    decision.as_deref(),
                    sink,
                );
                let run = {
                    let mut folders = self.folders.lock().unwrap();
                    let store = folders
                        .get_mut(folder_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    // An indeterminate reply is not permission to dispatch again.
                    if !matches!(&result, Err(err) if err.code == crate::agent::contract::session_port::SessionPortErrorCode::OutcomeUnknown)
                    {
                        store
                            .approval_claims
                            .remove(&(run_id.to_owned(), call_id.clone()));
                    }
                    let mode = result?;
                    if let Some(run) = store.runs_by_id.get_mut(run_id)
                        && !run.state.is_terminal()
                        && let Some(tool) = run
                            .tools
                            .iter_mut()
                            .find(|t| t.call_id == call_id && t.state == "waiting")
                    {
                        // A state change alone leaves every other subscriber's tool waiting.
                        tool.state = if allow { "approved" } else { "rejected" }.into();
                        store
                            .retired_approvals
                            .entry(run_id.to_owned())
                            .or_default()
                            .insert(call_id.clone());
                        run.updated_at = now_rfc3339();
                        let kind = RunEventKind::ToolUpdated { tool: tool.clone() };
                        let (event, session_id) = store.append_event(run_id, kind);
                        publish_event_to_subscribers(
                            &self.subscribers,
                            folder_id,
                            &session_id,
                            &event,
                        );
                    }
                    if mode == ServerExecutionMode::Streaming
                        && let Some(run) = store.runs_by_id.get_mut(run_id)
                        && run.state == DurableRunState::WaitingApproval
                        && !run.tools.iter().any(|tool| tool.state == "waiting")
                    {
                        run.state = DurableRunState::Running;
                        run.updated_at = now_rfc3339();
                        let (event, session_id) = store.append_event(
                            run_id,
                            RunEventKind::StateChanged {
                                state: DurableRunState::Running,
                                error_code: None,
                                error_message: None,
                            },
                        );
                        publish_event_to_subscribers(
                            &self.subscribers,
                            folder_id,
                            &session_id,
                            &event,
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
                    false,
                ),
            SessionControlAction::ResolveQuestion {
                request_id,
                answers,
                rejected,
            } => {
                let answer_rows = answers.into_iter().map(|entry| entry.answers).collect();
                self.resolve_question_run(
                    folder_id,
                    folder_root,
                    run_id,
                    &request_id,
                    answer_rows,
                    rejected,
                )
            }
            SessionControlAction::SetVisibility { .. } | SessionControlAction::Takeover => {
                Err(SessionPortError::unsupported(
                    "Shared folders on another computer do not support Cloud team visibility or takeover.",
                ))
            }
            SessionControlAction::Steer { text } => {
                {
                    let folders = self.folders.lock().unwrap();
                    if folders
                        .get(folder_id)
                        .and_then(|s| s.runs_by_id.get(run_id))
                        .is_none()
                    {
                        return Err(SessionPortError::not_found("Run not found."));
                    }
                }
                let sink = self.sink_for(folder_id, run_id);
                let _ = self
                    .executor
                    .steer_turn(folder_id, folder_root, run_id, &text, sink)?;
                let folders = self.folders.lock().unwrap();
                folders
                    .get(folder_id)
                    .and_then(|s| s.runs_by_id.get(run_id))
                    .cloned()
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))
            }
            SessionControlAction::SetControls { .. } | SessionControlAction::Retry => {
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
        rejected: bool,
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
        let mode = self.executor.start_resolve_question_with_rejection(
            folder_id,
            folder_root,
            run_id,
            request_id,
            answers,
            rejected,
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
                if run.questions.len() != before && mode == ServerExecutionMode::Streaming {
                    let remaining = run.questions.clone();
                    run.updated_at = now_rfc3339();
                    let (event, session_id) = store.append_event(
                        run_id,
                        RunEventKind::QuestionsUpdated {
                            questions: remaining,
                        },
                    );
                    publish_event_to_subscribers(&self.subscribers, folder_id, &session_id, &event);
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

impl po_server_runtime::agent_session::Channel1Handler for AgentSessionService {
    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.executor.catalog_changes()
    }

    fn project_changes(
        &self,
        grant: Option<&std::path::Path>,
    ) -> Option<tokio::sync::watch::Receiver<i64>> {
        self.project_store(grant)
            .ok()
            .map(|dir| dir.store.project_changes())
    }

    fn uses_saved_workspaces(&self) -> bool {
        self.machine_kind == MachineKind::RemoteComputer
            && matches!(self.directory, projects::DirectoryAccess::Personal(_))
    }

    fn session_root(
        &self,
        grant: Option<PathBuf>,
        session: &str,
    ) -> Result<Option<PathBuf>, SessionPortError> {
        self.resolve_saved_root(grant, session)
    }

    fn revoke_remote(&self, folder: Option<&str>, late_run: Option<&str>) {
        if self.machine_kind != MachineKind::RemoteComputer {
            return;
        }
        // Imported history may include turns that belong to the owner.
        // Only interrupt submissions received by this remote endpoint.
        let mut affected = Vec::new();
        let mut roots = HashSet::new();
        {
            if late_run.is_none() {
                let mut granted = self.remote_roots.lock().unwrap();
                granted.retain(|id, root| {
                    if folder.is_none_or(|fid| fid == id) {
                        roots.extend(root.iter().cloned());
                        return false;
                    }
                    true
                });
                for other in granted.values().flatten() {
                    roots.remove(other);
                }
            }
            let folders = self.folders.lock().unwrap();
            for (id, store) in folders.iter() {
                for (run_id, origin) in &store.remote_origins {
                    if folder.is_none_or(|fid| fid == origin)
                        && late_run.is_none_or(|late| late == run_id)
                        && store
                            .runs_by_id
                            .get(run_id)
                            .is_some_and(|run| !run.state.is_terminal())
                    {
                        let queued = store.runs_by_id[run_id].state == DurableRunState::Queued;
                        affected.push((!queued, id.clone(), run_id.clone()));
                    }
                }
            }
        }
        // The executor can synchronously call the run sink. Never hold
        // the folder store lock across that callback.
        // Remove waiting work before stopping its predecessor can drain it.
        affected.sort_by_key(|(running, _, _)| *running);
        for (_, id, run_id) in affected {
            if self
                .control_run(&id, None, &run_id, SessionControlAction::Stop)
                .is_err()
            {
                po_platform::diagnosticln!(
                    "Remote Agent interrupt was not confirmed after revocation"
                );
            }
        }
        for root in roots {
            self.executor.release_guest_root(&root);
        }
        self.wake_waiters();
    }

    fn handle_with_root(
        &self,
        folder: &str,
        root: Option<PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        if self.machine_kind == MachineKind::RemoteComputer
            && let Some(path) = root.as_ref()
        {
            self.remote_roots
                .lock()
                .unwrap()
                .entry(folder.to_owned())
                .or_default()
                .insert(path.clone());
        }
        self.handle_with_root(folder, root, request)
    }

    fn event_scope(
        &self,
        folder: &str,
        resolve: &po_server_runtime::agent_session::server::RootResolver,
    ) -> Result<String, SessionPortError> {
        if self.paired {
            Self::owner_scope(resolve(folder).as_deref())
        } else {
            Ok(folder.to_owned())
        }
    }

    fn subscribe_events(
        &self,
        folder: &str,
        run: Option<String>,
        session: Option<String>,
        after: u64,
        admissions_only: bool,
    ) -> Result<(String, Vec<RunEvent>, mpsc::UnboundedReceiver<RunEvent>), SessionPortError> {
        self.subscribe(folder, run, session, after, admissions_only)
    }

    fn unsubscribe_events(&self, id: &str) -> bool {
        self.unsubscribe_events(id)
    }

    fn poll_events_wait(
        &self,
        folder: &str,
        run: &str,
        after: u64,
        allow: &CapabilityCheck,
        cancelled: &AtomicBool,
        timeout: Duration,
    ) -> Result<Vec<RunEvent>, SessionPortError> {
        self.poll_events_wait(folder, run, after, allow, cancelled, timeout)
    }

    fn wake_waiters(&self) {
        self.wake_waiters();
    }
}
