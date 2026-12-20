//! Access-side Channel 1 wire client (`RemoteAgentSessionClient` /
//! `AgentSessionClient`) shared identically across Local Unix sockets and the
//! `puppyone-agent-session` SSH subsystem.
use super::protocol::{
    AGENT_SESSION_PROTOCOL_VERSION, AgentSessionRequest, AgentSessionResponse,
    MAX_AGENT_SESSION_LINE_BYTES, WirePush, WireRequest, WireResponse,
};
use crate::agent::contract::dto::DraftReference;
use crate::agent::contract::session_port::{
    BackgroundProcessInfo, BackgroundProcessOutput, DurableRun, MachineCapabilities,
    ModelConnectionsRead, ProviderAccountStatus, RunEvent, RunEventKind, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SessionSummary, StageReferenceInput, SubmitTurn,
};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Canonical alias for the unified Channel 1 client (local Unix socket or SSH).
pub type AgentSessionClient = RemoteAgentSessionClient;

/// Live run-event stream returned by [`RemoteAgentSessionClient::subscribe_events`]
/// or [`RemoteAgentSessionClient::subscribe_run_events`].
pub struct EventSubscription {
    pub subscription_id: String,
    pub events: mpsc::UnboundedReceiver<RunEvent>,
    /// `true` when events are pushed by a Channel 1 v2 Host; `false` when
    /// gracefully degraded to `poll_events` against a legacy v1 Host.
    pub is_push: bool,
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

/// Replies awaited by request id.
type PendingReplies =
    Arc<Mutex<HashMap<u64, oneshot::Sender<Result<AgentSessionResponse, SessionPortError>>>>>;

type PendingSubscriptions = Arc<Mutex<HashMap<u64, mpsc::UnboundedSender<RunEvent>>>>;
type ActiveSubscriptions = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<RunEvent>>>>;
type NegotiatedProtocol = Arc<Mutex<Option<(u32, Vec<String>)>>>;

/// Async multiplexed client over one `puppyone-agent-session` stream (local
/// Unix socket or SSH subsystem).
#[derive(Clone)]
pub struct RemoteAgentSessionClient {
    send: mpsc::UnboundedSender<String>,
    pending: PendingReplies,
    pending_subscriptions: PendingSubscriptions,
    subscriptions: ActiveSubscriptions,
    push_confirmed: Arc<AtomicBool>,
    negotiated: Arc<Mutex<Option<MachineCapabilities>>>,
    negotiated_protocol: NegotiatedProtocol,
    catalog_changes: watch::Receiver<()>,
    project_changes: watch::Receiver<()>,
    workspace_session: Option<String>,
    next_id: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
}

impl RemoteAgentSessionClient {
    pub fn new<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        let (catalog_tx, catalog_changes) = watch::channel(());
        let (project_tx, project_changes) = watch::channel(());
        let client = Self {
            project_changes,
            workspace_session: None,
            catalog_changes,
            send: spawn_writer(write),
            pending: Arc::default(),
            pending_subscriptions: Arc::default(),
            subscriptions: Arc::default(),
            push_confirmed: Arc::default(),
            negotiated: Arc::default(),
            negotiated_protocol: Arc::default(),
            next_id: Arc::new(AtomicU64::new(1)),
            closed: Arc::default(),
        };
        let pending = client.pending.clone();
        let pending_subscriptions = client.pending_subscriptions.clone();
        let subscriptions = client.subscriptions.clone();
        let closed = client.closed.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(read);
            while let Some(raw) = next_line(&mut reader).await {
                let Ok(frame) = serde_json::from_slice::<WireResponse>(&raw) else {
                    break;
                };
                if let Some(push) = frame.push {
                    match push {
                        WirePush::ProjectDirectoryChanged => {
                            project_tx.send_replace(());
                        }
                        WirePush::AgentCatalogChanged => {
                            catalog_tx.send_replace(());
                        }
                        WirePush::RunEvents {
                            subscription_id,
                            events,
                        } => {
                            let tx = subscriptions.lock().unwrap().get(&subscription_id).cloned();
                            if let Some(tx) = tx {
                                let mut receiver_dropped = false;
                                for event in events {
                                    if tx.send(event).is_err() {
                                        receiver_dropped = true;
                                        break;
                                    }
                                }
                                if receiver_dropped {
                                    subscriptions.lock().unwrap().remove(&subscription_id);
                                }
                            }
                        }
                        WirePush::SubscriptionClosed {
                            subscription_id, ..
                        } => {
                            subscriptions.lock().unwrap().remove(&subscription_id);
                        }
                    }
                    continue;
                }

                // Move pending push-subscription channel BEFORE delivering the
                // RPC reply and BEFORE reading the next push frame so zero
                // pushed events can race ahead of registration.
                if let Some(AgentSessionResponse::Subscribed { subscription_id }) =
                    frame.result.as_ref()
                {
                    if let Some(tx) = pending_subscriptions.lock().unwrap().remove(&frame.id) {
                        subscriptions
                            .lock()
                            .unwrap()
                            .insert(subscription_id.clone(), tx);
                    }
                } else {
                    pending_subscriptions.lock().unwrap().remove(&frame.id);
                }

                let waiter = pending.lock().unwrap().remove(&frame.id);
                if let Some(tx) = waiter {
                    let outcome = match (frame.result, frame.error) {
                        (Some(res), _) => Ok(res),
                        (_, Some(err)) => Err(err),
                        (None, None) => Err(SessionPortError::unavailable(
                            "Remote host returned an empty Channel 1 reply.",
                        )),
                    };
                    let _ = tx.send(outcome);
                }
            }
            closed.store(true, Ordering::SeqCst);
            // Drop the replies so the sender can distinguish an interrupted
            // mutation from an explicit pre-admission refusal by the Host.
            pending.lock().unwrap().clear();
            pending_subscriptions.lock().unwrap().clear();
            subscriptions.lock().unwrap().clear();
        });
        client
    }

    pub fn for_session(mut self, session: Option<String>) -> Self {
        self.workspace_session = session;
        self
    }

    pub fn project_changes(&self) -> watch::Receiver<()> {
        let mut changes = self.project_changes.clone();
        changes.mark_unchanged();
        changes
    }

    pub fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    /// Seeds the negotiated protocol version and supported op list learned from
    /// an out-of-band handshake (e.g. local Unix socket `welcome` or in-process
    /// Channel 1 v2 duplex service), avoiding a full provider-discovery
    /// `Capabilities` round-trip before running v2 operations like staging.
    pub fn with_negotiated_protocol(
        self,
        protocol_version: u32,
        supported_ops: Vec<String>,
    ) -> Self {
        *self.negotiated_protocol.lock().unwrap() = Some((protocol_version, supported_ops));
        self
    }

    /// Returns the cached negotiated Channel 1 protocol version if
    /// [`Self::capabilities`] or [`Self::with_negotiated_protocol`] has been
    /// recorded on this connection.
    pub fn negotiated_protocol_version(&self) -> Option<u32> {
        if let Some(version) = self
            .negotiated
            .lock()
            .unwrap()
            .as_ref()
            .map(|caps| caps.protocol_version)
        {
            return Some(version);
        }
        self.negotiated_protocol
            .lock()
            .unwrap()
            .as_ref()
            .map(|(version, _)| *version)
    }

    async fn ensure_op_supported(
        &self,
        op: &str,
        min_version: u32,
    ) -> Result<(), SessionPortError> {
        if min_version <= 1 {
            return Ok(());
        }
        if let Some((version, ops)) = self.negotiated_protocol.lock().unwrap().clone() {
            if version < min_version || (!ops.is_empty() && !ops.iter().any(|item| item == op)) {
                return Err(SessionPortError::unsupported(format!(
                    "Host Channel 1 protocol v{version} does not support '{op}'."
                )));
            }
            return Ok(());
        }
        let cached = self.negotiated.lock().unwrap().clone();
        let caps = match cached {
            Some(caps) => caps,
            None => self.capabilities().await?,
        };
        if caps.protocol_version < min_version || !caps.supports_op(op) {
            return Err(SessionPortError::unsupported(format!(
                "Host Channel 1 protocol v{} does not support '{op}'.",
                caps.protocol_version
            )));
        }
        Ok(())
    }

    async fn send_request_with_id(
        &self,
        id: u64,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        if !self.is_open() {
            return Err(SessionPortError::unavailable(
                "Remote host Channel 1 channel is closed.",
            ));
        }
        let mutation = matches!(
            &request,
            AgentSessionRequest::Submit { .. } | AgentSessionRequest::Control { .. }
        );
        let wire = serde_json::to_string(&WireRequest {
            id,
            workspace_session: self.workspace_session.clone(),
            request,
        })
        .map_err(|err| SessionPortError::invalid_input(err.to_string()))?;
        if wire.len() > MAX_AGENT_SESSION_LINE_BYTES {
            return Err(SessionPortError::payload_too_large(
                "Channel 1 request exceeds wire frame limit.",
            ));
        }

        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if !self.is_open() || self.send.send(wire).is_err() {
            self.pending.lock().unwrap().remove(&id);
            self.closed.store(true, Ordering::SeqCst);
            return Err(SessionPortError::unavailable(
                "Remote host Channel 1 channel closed before send.",
            ));
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) if mutation => Err(SessionPortError::outcome_unknown(
                "Channel 1 disconnected after dispatch and before the receipt.",
            )),
            Ok(Err(_)) => Err(SessionPortError::unavailable(
                "Remote host Channel 1 channel disconnected.",
            )),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(SessionPortError::outcome_unknown(
                    "Timed out waiting for remote host Channel 1 reply.",
                ))
            }
        }
    }

    pub async fn request(
        &self,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.send_request_with_id(id, request).await
    }

    async fn request_negotiated(
        &self,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        self.ensure_op_supported(request.op_name(), request.min_protocol_version())
            .await?;
        self.request(request).await
    }

    pub async fn capabilities(&self) -> Result<MachineCapabilities, SessionPortError> {
        self.query_capabilities(None, false, None).await
    }

    /// The manifest for `runtime_id` alone: the Host inspects only that
    /// runtime (`refresh` rereads it past the Host's caches). A Host that
    /// predates the request's fields answers with every runtime instead.
    pub async fn runtime_capabilities(
        &self,
        runtime_id: String,
        refresh: bool,
    ) -> Result<MachineCapabilities, SessionPortError> {
        self.query_capabilities(Some(runtime_id), refresh, None)
            .await
    }

    pub fn catalog_changes(&self) -> watch::Receiver<()> {
        let mut changes = self.catalog_changes.clone();
        changes.mark_unchanged();
        changes
    }

    pub async fn query_capabilities(
        &self,
        runtime_id: Option<String>,
        refresh: bool,
        catalog: Option<crate::agent::contract::session_port::AgentCatalogMode>,
    ) -> Result<MachineCapabilities, SessionPortError> {
        match self
            .request(AgentSessionRequest::Capabilities {
                catalog,
                runtime_id,
                refresh,
            })
            .await?
        {
            AgentSessionResponse::Capabilities { capabilities } => {
                *self.negotiated.lock().unwrap() = Some(capabilities.clone());
                Ok(capabilities)
            }
            _ => Err(SessionPortError::unavailable(
                "Unexpected capabilities reply.",
            )),
        }
    }

    pub async fn project_directory(
        &self,
        mut edits: Vec<crate::agent::contract::chat_directory::ProjectEdit>,
    ) -> Result<crate::agent::contract::chat_directory::ProjectDirectory, SessionPortError> {
        use crate::agent::contract::chat_directory::ProjectDirectory;
        let mut all = ProjectDirectory::default();
        loop {
            let offset = all.sessions.len();
            let reply = self
                .request(AgentSessionRequest::ProjectDirectory {
                    edits: std::mem::take(&mut edits),
                    offset,
                    revision: all.revision.clone(),
                })
                .await?;
            let AgentSessionResponse::Projects { directory, next } = reply else {
                return Err(SessionPortError::unavailable(
                    "Unexpected project directory response.",
                ));
            };
            if directory.revision.is_empty() || (offset != 0 && all.revision != directory.revision)
            {
                return Err(SessionPortError::conflict("Project directory changed."));
            }
            if offset == 0 {
                all.projects = directory.projects;
                all.revision = directory.revision;
            }
            all.sessions.extend(directory.sessions);
            if next == 0 {
                return Ok(all);
            }
            if next <= offset || next != all.sessions.len() {
                return Err(SessionPortError::conflict(
                    "Invalid project directory cursor.",
                ));
            }
        }
    }

    pub async fn list_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.list_sessions_with_options(limit, false).await
    }

    /// Read one consistent directory across bounded frames. Never prune
    /// cached rows from a legacy Host's possibly truncated first page.
    pub async fn chat_directory(&self) -> Result<(Vec<SessionSummary>, bool), SessionPortError> {
        const PAGE: usize = 100;
        let mut rows = Vec::new();
        let mut snapshot = String::new();
        loop {
            let reply = self
                .request(AgentSessionRequest::ListSessions {
                    directory: Some((rows.len(), snapshot.clone())),
                    limit: PAGE,
                    include_archived: false,
                })
                .await?;
            let AgentSessionResponse::Sessions {
                sessions,
                directory,
            } = reply
            else {
                return Err(SessionPortError::unavailable("Unexpected directory reply."));
            };
            let Some((next, version)) = directory else {
                if !rows.is_empty() {
                    return Err(SessionPortError::unavailable("Host directory changed."));
                }
                let complete = sessions.len() < PAGE;
                return Ok((sessions, complete));
            };
            if (!rows.is_empty() && snapshot != version)
                || (next != 0 && (sessions.is_empty() || next != rows.len() + sessions.len()))
            {
                return Err(SessionPortError::unavailable("Host directory changed."));
            }
            rows.extend(sessions);
            if next == 0 {
                return Ok((rows, true));
            }
            snapshot = version;
        }
    }

    pub async fn list_sessions_with_options(
        &self,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        match self
            .request(AgentSessionRequest::ListSessions {
                directory: None,
                limit,
                include_archived,
            })
            .await?
        {
            AgentSessionResponse::Sessions { sessions, .. } => Ok(sessions),
            _ => Err(SessionPortError::unavailable("Unexpected sessions reply.")),
        }
    }

    pub async fn get_runs(&self, session_id: String) -> Result<Vec<DurableRun>, SessionPortError> {
        self.session_runs(session_id).await.map(|(_, runs)| runs)
    }

    pub async fn session_runs(
        &self,
        session_id: String,
    ) -> Result<(Option<SessionSummary>, Vec<DurableRun>), SessionPortError> {
        match self
            .request(AgentSessionRequest::GetRuns {
                session_id: session_id.clone(),
            })
            .await?
        {
            AgentSessionResponse::Runs { session, runs } => {
                if session.as_ref().is_some_and(|s| s.id != session_id)
                    || runs.iter().any(|r| r.session_id != session_id)
                {
                    return Err(SessionPortError::conflict(
                        "Unexpected chat in history reply.",
                    ));
                }
                Ok((session, runs))
            }
            _ => Err(SessionPortError::unavailable("Unexpected runs reply.")),
        }
    }

    pub async fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        match self.request(AgentSessionRequest::Submit { turn }).await? {
            AgentSessionResponse::Run { run } => Ok(run),
            _ => Err(SessionPortError::outcome_unknown(
                "Unexpected submit reply.",
            )),
        }
    }

    pub async fn receipt(
        &self,
        request_id: String,
    ) -> Result<Option<DurableRun>, SessionPortError> {
        match self
            .request(AgentSessionRequest::Receipt { request_id })
            .await?
        {
            AgentSessionResponse::Receipt { run } => Ok(run),
            _ => Err(SessionPortError::unavailable("Unexpected receipt reply.")),
        }
    }

    pub async fn poll_events(
        &self,
        run_id: String,
        after_seq: u64,
    ) -> Result<Vec<RunEvent>, SessionPortError> {
        match self
            .request(AgentSessionRequest::PollEvents { run_id, after_seq })
            .await?
        {
            AgentSessionResponse::Events { events } => Ok(events),
            _ => Err(SessionPortError::unavailable("Unexpected events reply.")),
        }
    }

    pub async fn control(
        &self,
        run_id: String,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match self
            .request(AgentSessionRequest::Control { run_id, action })
            .await?
        {
            AgentSessionResponse::Run { run } => Ok(run),
            _ => Err(SessionPortError::unavailable("Unexpected control reply.")),
        }
    }

    // --- Channel 1 v2 Session management ---

    pub async fn fork_session(
        &self,
        session_id: String,
        message_id: Option<String>,
    ) -> Result<SessionSummary, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ForkSession {
                session_id,
                message_id,
            })
            .await?
        {
            AgentSessionResponse::Session { session } => Ok(session),
            _ => Err(SessionPortError::unavailable(
                "Unexpected fork_session reply.",
            )),
        }
    }

    pub async fn archive_session(
        &self,
        session_id: String,
        archived: bool,
        archive_native: bool,
    ) -> Result<bool, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ArchiveSession {
                session_id,
                archived,
                archive_native,
            })
            .await?
        {
            AgentSessionResponse::SessionArchived { archived, .. } => Ok(archived),
            _ => Err(SessionPortError::unavailable(
                "Unexpected archive_session reply.",
            )),
        }
    }

    pub async fn delete_session(
        &self,
        session_id: String,
        delete_native: bool,
    ) -> Result<(bool, bool), SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::DeleteSession {
                session_id,
                delete_native,
            })
            .await?
        {
            AgentSessionResponse::SessionDeleted {
                deleted,
                native_deleted,
                ..
            } => Ok((deleted, native_deleted)),
            _ => Err(SessionPortError::unavailable(
                "Unexpected delete_session reply.",
            )),
        }
    }

    pub async fn compact_session(&self, session_id: String) -> Result<bool, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::CompactSession { session_id })
            .await?
        {
            AgentSessionResponse::SessionCompacted { compacted, .. } => Ok(compacted),
            _ => Err(SessionPortError::unavailable(
                "Unexpected compact_session reply.",
            )),
        }
    }

    // --- Channel 1 v2 File references ---

    pub async fn stage_references(
        &self,
        epoch: String,
        files: Vec<StageReferenceInput>,
    ) -> Result<Vec<DraftReference>, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::StageReferences { epoch, files })
            .await?
        {
            AgentSessionResponse::References { references } => Ok(references),
            _ => Err(SessionPortError::unavailable(
                "Unexpected stage_references reply.",
            )),
        }
    }

    pub async fn revoke_references(&self, tokens: Vec<String>) -> Result<usize, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::RevokeReferences { tokens })
            .await?
        {
            AgentSessionResponse::Revoked { revoked_count } => Ok(revoked_count),
            _ => Err(SessionPortError::unavailable(
                "Unexpected revoke_references reply.",
            )),
        }
    }

    pub async fn resolve_workspace_references(
        &self,
        paths: Vec<String>,
    ) -> Result<Vec<DraftReference>, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ResolveWorkspaceReferences { paths })
            .await?
        {
            AgentSessionResponse::References { references } => Ok(references),
            _ => Err(SessionPortError::unavailable(
                "Unexpected resolve_workspace_references reply.",
            )),
        }
    }

    // --- Channel 1 v2 Model connections & compute account reads ---

    pub async fn list_model_connections(
        &self,
        refresh: bool,
    ) -> Result<ModelConnectionsRead, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ListModelConnections { refresh })
            .await?
        {
            AgentSessionResponse::ModelConnections { snapshot } => Ok(snapshot),
            _ => Err(SessionPortError::unavailable(
                "Unexpected list_model_connections reply.",
            )),
        }
    }

    pub async fn read_account(
        &self,
        runtime_id: Option<String>,
        refresh: bool,
    ) -> Result<ProviderAccountStatus, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ReadAccount {
                runtime_id,
                refresh,
            })
            .await?
        {
            AgentSessionResponse::Account { status } => Ok(status),
            _ => Err(SessionPortError::unavailable(
                "Unexpected read_account reply.",
            )),
        }
    }

    // --- Channel 1 v2 Background process management ---

    pub async fn list_background_processes(
        &self,
        session_id: Option<String>,
    ) -> Result<Vec<BackgroundProcessInfo>, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ListBackgroundProcesses { session_id })
            .await?
        {
            AgentSessionResponse::BackgroundProcesses { processes } => Ok(processes),
            _ => Err(SessionPortError::unavailable(
                "Unexpected list_background_processes reply.",
            )),
        }
    }

    pub async fn read_background_process_output(
        &self,
        process_id: String,
        offset: u64,
        max_bytes: usize,
    ) -> Result<BackgroundProcessOutput, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::ReadBackgroundProcessOutput {
                process_id,
                offset,
                max_bytes,
            })
            .await?
        {
            AgentSessionResponse::BackgroundProcessOutput { output } => Ok(output),
            _ => Err(SessionPortError::unavailable(
                "Unexpected read_background_process_output reply.",
            )),
        }
    }

    pub async fn stop_background_process(
        &self,
        process_id: String,
        force: bool,
    ) -> Result<BackgroundProcessInfo, SessionPortError> {
        match self
            .request_negotiated(AgentSessionRequest::StopBackgroundProcess { process_id, force })
            .await?
        {
            AgentSessionResponse::BackgroundProcess { process } => Ok(process),
            _ => Err(SessionPortError::unavailable(
                "Unexpected stop_background_process reply.",
            )),
        }
    }

    // --- Channel 1 v2 Push event subscriptions & graceful v1 fallback ---

    /// Subscribes to live pushed [`RunEvent`] frames on this multiplexed Channel 1
    /// connection (requires Channel 1 v2).
    pub async fn subscribe_events(
        &self,
        run_id: Option<String>,
        session_id: Option<String>,
        after_seq: u64,
    ) -> Result<EventSubscription, SessionPortError> {
        self.subscribe(run_id, session_id, after_seq, false).await
    }

    /// Register before reading the history snapshot. Older v2 Hosts ignore
    /// the extra field; don't ask them to replay every retained token.
    pub async fn watch_session(
        &self,
        session_id: String,
    ) -> Result<EventSubscription, SessionPortError> {
        self.subscribe(None, Some(session_id), u64::MAX, true).await
    }

    async fn subscribe(
        &self,
        run_id: Option<String>,
        session_id: Option<String>,
        after_seq: u64,
        admissions_only: bool,
    ) -> Result<EventSubscription, SessionPortError> {
        // A read-only watch must not discover every installed CLI on an
        // unnegotiated SSH connection. The subscription itself is a safe
        // capability probe; older endpoints can explicitly reject it.
        if self.negotiated_protocol_version().is_some()
            || (!admissions_only && !self.push_confirmed.load(Ordering::Relaxed))
        {
            self.ensure_op_supported("subscribe_events", AGENT_SESSION_PROTOCOL_VERSION)
                .await?;
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        self.pending_subscriptions
            .lock()
            .unwrap()
            .insert(id, event_tx);
        let reply = self
            .send_request_with_id(
                id,
                AgentSessionRequest::SubscribeEvents {
                    run_id,
                    session_id,
                    after_seq,
                    admissions_only,
                },
            )
            .await;
        match reply {
            Ok(AgentSessionResponse::Subscribed { subscription_id }) => {
                self.push_confirmed.store(true, Ordering::Relaxed);
                Ok(EventSubscription {
                    subscription_id,
                    events: event_rx,
                    is_push: true,
                })
            }
            Ok(_) => {
                self.pending_subscriptions.lock().unwrap().remove(&id);
                Err(SessionPortError::unavailable(
                    "Unexpected subscribe_events reply.",
                ))
            }
            Err(err) => {
                self.pending_subscriptions.lock().unwrap().remove(&id);
                Err(err)
            }
        }
    }

    /// Cancels an active push subscription on the Host (or tears down a local
    /// v1 polling fallback subscription).
    pub async fn unsubscribe_events(
        &self,
        subscription_id: String,
    ) -> Result<bool, SessionPortError> {
        let registered = self
            .subscriptions
            .lock()
            .unwrap()
            .remove(&subscription_id)
            .is_some();
        if subscription_id.starts_with("poll-fallback-") {
            return Ok(true);
        }
        let request = AgentSessionRequest::UnsubscribeEvents { subscription_id };
        let reply = if registered || self.push_confirmed.load(Ordering::Relaxed) {
            self.request(request).await?
        } else {
            self.request_negotiated(request).await?
        };
        match reply {
            AgentSessionResponse::Unsubscribed { removed, .. } => Ok(removed),
            _ => Err(SessionPortError::unavailable(
                "Unexpected unsubscribe_events reply.",
            )),
        }
    }

    /// Subscribes to events for `run_id`, preferring zero-latency Channel 1 v2
    /// push frames and automatically falling back to `poll_events` when talking
    /// to an older Channel 1 v1 Host.
    pub async fn subscribe_run_events(
        &self,
        run_id: String,
        after_seq: u64,
    ) -> Result<EventSubscription, SessionPortError> {
        match self
            .subscribe_events(Some(run_id.clone()), None, after_seq)
            .await
        {
            Ok(sub) => Ok(sub),
            Err(err) if err.code == SessionPortErrorCode::Unsupported => {
                let (tx, rx) = mpsc::unbounded_channel();
                let sub_id = format!(
                    "poll-fallback-{}",
                    self.next_id.fetch_add(1, Ordering::SeqCst)
                );
                let client = self.clone();
                tokio::spawn(async move {
                    let mut cursor = after_seq;
                    while !tx.is_closed() && client.is_open() {
                        match client.poll_events(run_id.clone(), cursor).await {
                            Ok(events) => {
                                if events.is_empty() {
                                    tokio::time::sleep(FALLBACK_POLL_INTERVAL).await;
                                    continue;
                                }
                                let mut terminal = false;
                                for ev in events {
                                    cursor = cursor.max(ev.seq);
                                    if matches!(ev.kind, RunEventKind::Terminal { .. }) {
                                        terminal = true;
                                    }
                                    if tx.send(ev).is_err() {
                                        return;
                                    }
                                }
                                if terminal {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
                Ok(EventSubscription {
                    subscription_id: sub_id,
                    events: rx,
                    is_push: false,
                })
            }
            Err(err) => Err(err),
        }
    }
}
