//! Host-side Channel 1 daemon (`HostAgentSessionService`) serving the
//! `puppyone-agent-session` SSH subsystem.
//!
//! Enforces `Capability::Agent` on every request, isolates durable session/run
//! state strictly per `folder_id`, deduplicates retries by `request_id`, and
//! serves cursor-ordered (`after_seq`) events across reconnects.
use super::protocol::{
    AgentSessionRequest, AgentSessionResponse, MAX_AGENT_SESSION_LINE_BYTES,
    MAX_SESSION_REQUESTS_IN_FLIGHT, WireRequest, WireResponse,
};
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, DurableToolCall, MachineCapabilities, ProviderCapability,
    RunEvent, RunEventKind, SessionControlAction, SessionPortError, SessionSummary, SubmitTurn,
};
use crate::workspace::hosts::lines::Allow;
use crate::workspace::hosts::protocol::{Capability, LAUNCHERS};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// Maximum retained incremental events per run before falling back to a `Reset`
/// snapshot for severely lagging cursors.
const MAX_RETAINED_EVENTS_PER_RUN: usize = 512;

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

/// Pluggable host-side runtime executor driven by [`HostAgentSessionService`].
///
/// Production uses [`DefaultHostAgentExecutor`] to inspect installed host CLI
/// launchers; tests inject deterministic in-memory executors.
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
    fn stop(&self, _folder_id: &str, _run_id: &str) -> Result<(), SessionPortError> {
        Ok(())
    }
}

/// Default host executor advertising non-shell Agent launchers present on this
/// host's `PATH`.
pub struct DefaultHostAgentExecutor;

impl HostAgentExecutor for DefaultHostAgentExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        let mut providers = Vec::new();
        for launcher in LAUNCHERS {
            if launcher == "shell" {
                continue;
            }
            if executable_on_path(launcher) {
                providers.push(ProviderCapability {
                    id: launcher.to_owned(),
                    display_name: launcher.to_owned(),
                    icon_key: Some(launcher.to_owned()),
                    models: Vec::new(),
                    modes: Vec::new(),
                });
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
            .unwrap_or("pi");
        if !LAUNCHERS.contains(&requested) || requested == "shell" {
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

/// Per-host durable Channel 1 session service mounted onto [`super::super::ssh::HostSsh`].
pub struct HostAgentSessionService {
    executor: Arc<dyn HostAgentExecutor>,
    folders: Mutex<HashMap<String, FolderStore>>,
}

impl HostAgentSessionService {
    pub fn new(executor: Arc<dyn HostAgentExecutor>) -> Self {
        Self {
            executor,
            folders: Mutex::default(),
        }
    }

    pub fn with_default_executor() -> Self {
        Self::new(Arc::new(DefaultHostAgentExecutor))
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        MachineCapabilities::remote_host(self.executor.providers())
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
                let folders = self.folders.lock().unwrap();
                let mut sessions: Vec<SessionSummary> = folders
                    .get(folder_id)
                    .map(|store| store.sessions.values().cloned().collect())
                    .unwrap_or_default();
                sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
                if limit > 0 {
                    sessions.truncate(limit);
                }
                Ok(AgentSessionResponse::Sessions { sessions })
            }
            AgentSessionRequest::GetRuns { session_id } => {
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
                let folders = self.folders.lock().unwrap();
                let Some(store) = folders.get(folder_id) else {
                    return Err(SessionPortError::not_found("Run not found."));
                };
                let Some(run) = store.runs_by_id.get(&run_id) else {
                    return Err(SessionPortError::not_found("Run not found."));
                };
                let retained = store.events_by_run.get(&run_id);
                let earliest_seq = retained
                    .and_then(|list| list.first())
                    .map(|e| e.seq)
                    .unwrap_or(1);
                if after_seq > run.sequence || (after_seq > 0 && after_seq + 1 < earliest_seq) {
                    return Ok(AgentSessionResponse::Events {
                        events: vec![RunEvent {
                            run_id: run_id.clone(),
                            seq: run.sequence,
                            kind: RunEventKind::Reset {
                                run: Box::new(run.clone()),
                            },
                        }],
                    });
                }
                let events = retained
                    .map(|list| {
                        list.iter()
                            .filter(|event| event.seq > after_seq)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(AgentSessionResponse::Events { events })
            }
            AgentSessionRequest::Submit { turn } => {
                let run = self.submit_turn(folder_id, folder_root, turn)?;
                Ok(AgentSessionResponse::Run { run })
            }
            AgentSessionRequest::Control { run_id, action } => {
                let run = self.control_run(folder_id, &run_id, action)?;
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
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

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

        let outcome = self.executor.execute(HostExecutionContext {
            folder_id: folder_id.to_owned(),
            folder_root,
            run_id: run_id.clone(),
            session_id,
            turn,
        });

        let mut folders = self.folders.lock().unwrap();
        let store = folders.entry(folder_id.to_owned()).or_default();
        self.apply_outcome(store, &run_id, outcome);
        Ok(store
            .runs_by_id
            .get(&run_id)
            .cloned()
            .expect("run present after outcome"))
    }

    fn apply_outcome(
        &self,
        store: &mut FolderStore,
        run_id: &str,
        outcome: Result<HostExecutionOutput, SessionPortError>,
    ) {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        match outcome {
            Ok(out) => {
                for tool in &out.tools {
                    if let Some(run) = store.runs_by_id.get_mut(run_id) {
                        if let Some(existing) =
                            run.tools.iter_mut().find(|t| t.call_id == tool.call_id)
                        {
                            *existing = tool.clone();
                        } else {
                            run.tools.push(tool.clone());
                        }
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
                if let Some(run) = store.runs_by_id.get_mut(run_id) {
                    run.state = out.state;
                    run.error_code = out.error_code.clone();
                    run.updated_at = now;
                }
                if out.state.is_terminal() {
                    let snapshot = store
                        .runs_by_id
                        .get(run_id)
                        .cloned()
                        .expect("run present for terminal event");
                    let mut final_snapshot = snapshot;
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
    }

    fn control_run(
        &self,
        folder_id: &str,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.executor.stop(folder_id, run_id)?;
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                let run = store
                    .runs_by_id
                    .get_mut(run_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                run.stop_requested = true;
                if run.state.is_active() {
                    run.state = DurableRunState::Stopped;
                    let mut snap = run.clone();
                    snap.sequence += 1;
                    store.append_event(
                        run_id,
                        RunEventKind::Terminal {
                            run: Box::new(snap),
                        },
                    );
                }
                Ok(store.runs_by_id.get(run_id).cloned().unwrap())
            }
            SessionControlAction::ResolveApproval {
                call_id, allow, ..
            } => {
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
                let resumed = self
                    .executor
                    .resolve_approval(folder_id, run_id, &call_id, allow)?;
                let mut folders = self.folders.lock().unwrap();
                let store = folders
                    .get_mut(folder_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                if let Some(run) = store.runs_by_id.get_mut(run_id)
                    && let Some(tool) = run.tools.iter_mut().find(|t| t.call_id == call_id)
                {
                    tool.state = if allow { "approved" } else { "rejected" }.into();
                }
                if let Some(out) = resumed {
                    self.apply_outcome(store, run_id, Ok(out));
                }
                Ok(store.runs_by_id.get(run_id).cloned().unwrap())
            }
            SessionControlAction::SetVisibility { .. } | SessionControlAction::Takeover => {
                Err(SessionPortError::unsupported(
                    "Remote Host folders do not support Cloud team visibility or takeover.",
                ))
            }
            SessionControlAction::Steer { .. } | SessionControlAction::AnswerQuestion { .. } => {
                let folders = self.folders.lock().unwrap();
                folders
                    .get(folder_id)
                    .and_then(|s| s.runs_by_id.get(run_id))
                    .cloned()
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))
            }
        }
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
/// request so revoking consent takes immediate effect.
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
        let send = send.clone();
        let inflight = inflight.clone();
        tokio::spawn(async move {
            let outcome = tokio::task::spawn_blocking(move || {
                if !allow(Capability::Agent) {
                    return Err(SessionPortError::permission_denied(
                        "folder.agent capability is revoked or unavailable.",
                    ));
                }
                let folder_root = resolve_root(&folder);
                service.handle_with_root(&folder, folder_root, frame.request)
            })
            .await
            .unwrap_or_else(|_| Err(SessionPortError::unavailable("Host session worker panicked.")));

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
}
