//! Access-side Channel 1 client (`RemoteAgentSessionClient` + sync
//! [`RemoteAgentSessionPort`]) over the `puppyone-agent-session` SSH subsystem.
use super::protocol::{
    AgentSessionRequest, AgentSessionResponse, MAX_AGENT_SESSION_LINE_BYTES, WireRequest,
    WireResponse,
};
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, MachineCapabilities, RunEvent, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SessionSummary, SubmitTurn,
};
use crate::workspace::hosts::remote::{Hosts, runtime};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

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

/// Async multiplexed client over one `puppyone-agent-session` SSH subsystem stream.
#[derive(Clone)]
pub struct RemoteAgentSessionClient {
    send: mpsc::UnboundedSender<String>,
    pending: PendingReplies,
    next_id: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
}

impl RemoteAgentSessionClient {
    pub fn new<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        let client = Self {
            send: spawn_writer(write),
            pending: Arc::default(),
            next_id: Arc::new(AtomicU64::new(1)),
            closed: Arc::default(),
        };
        let pending = client.pending.clone();
        let closed = client.closed.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(read);
            while let Some(raw) = next_line(&mut reader).await {
                let Ok(frame) = serde_json::from_slice::<WireResponse>(&raw) else {
                    break;
                };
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
            let mut waiters = pending.lock().unwrap();
            for (_, tx) in waiters.drain() {
                let _ = tx.send(Err(SessionPortError::unavailable(
                    "Remote host Channel 1 connection closed.",
                )));
            }
        });
        client
    }

    pub fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    pub async fn request(
        &self,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        if !self.is_open() {
            return Err(SessionPortError::unavailable(
                "Remote host Channel 1 channel is closed.",
            ));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let wire = serde_json::to_string(&WireRequest { id, request })
            .map_err(|err| SessionPortError::invalid_input(err.to_string()))?;
        if wire.len() > MAX_AGENT_SESSION_LINE_BYTES {
            return Err(SessionPortError::payload_too_large(
                "Channel 1 request exceeds wire frame limit.",
            ));
        }

        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if self.send.send(wire).is_err() {
            self.pending.lock().unwrap().remove(&id);
            self.closed.store(true, Ordering::SeqCst);
            return Err(SessionPortError::unavailable(
                "Remote host Channel 1 channel closed before send.",
            ));
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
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

    pub async fn capabilities(&self) -> Result<MachineCapabilities, SessionPortError> {
        match self.request(AgentSessionRequest::Capabilities).await? {
            AgentSessionResponse::Capabilities { capabilities } => Ok(capabilities),
            _ => Err(SessionPortError::unavailable(
                "Unexpected capabilities reply.",
            )),
        }
    }

    pub async fn list_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        match self
            .request(AgentSessionRequest::ListSessions { limit })
            .await?
        {
            AgentSessionResponse::Sessions { sessions } => Ok(sessions),
            _ => Err(SessionPortError::unavailable("Unexpected sessions reply.")),
        }
    }

    pub async fn get_runs(&self, session_id: String) -> Result<Vec<DurableRun>, SessionPortError> {
        match self
            .request(AgentSessionRequest::GetRuns { session_id })
            .await?
        {
            AgentSessionResponse::Runs { runs } => Ok(runs),
            _ => Err(SessionPortError::unavailable("Unexpected runs reply.")),
        }
    }

    pub async fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        match self.request(AgentSessionRequest::Submit { turn }).await? {
            AgentSessionResponse::Run { run } => Ok(run),
            _ => Err(SessionPortError::unavailable("Unexpected submit reply.")),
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
}

/// Synchronous [`AgentSessionPort`] adapter over [`RemoteAgentSessionClient`],
/// letting shared chat controllers talk to Machine B (`RemoteHost`) through
/// the exact same trait as Local and Cloud.
#[derive(Clone)]
pub struct RemoteAgentSessionPort {
    client: RemoteAgentSessionClient,
    cached_capabilities: Arc<Mutex<Option<MachineCapabilities>>>,
}

impl RemoteAgentSessionPort {
    pub fn new(client: RemoteAgentSessionClient) -> Self {
        Self {
            client,
            cached_capabilities: Arc::default(),
        }
    }

    fn run_async<F, T>(&self, future: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
            Err(_) => runtime().block_on(future),
        }
    }
}

impl AgentSessionPort for RemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        if let Some(cached) = self.cached_capabilities.lock().unwrap().clone() {
            return cached;
        }
        match self.run_async(self.client.capabilities()) {
            Ok(caps) => {
                *self.cached_capabilities.lock().unwrap() = Some(caps.clone());
                caps
            }
            Err(_) => MachineCapabilities::remote_host(Vec::new()),
        }
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.run_async(self.client.list_sessions(limit))
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.run_async(self.client.get_runs(session_id.to_owned()))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        self.run_async(self.client.submit(turn))
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        self.run_async(self.client.receipt(request_id.to_owned()))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.run_async(self.client.poll_events(run_id.to_owned(), after_seq))
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        self.run_async(self.client.control(run_id.to_owned(), action))
    }
}

/// Zero-blocking lazy [`AgentSessionPort`] wrapper over [`Hosts::agent_session_port`].
///
/// Instantiated synchronously on the UI thread (`0ms`) when opening a remote
/// computer's session in ADE View; lazily opens Channel 1 over SSH on the
/// controller's background worker thread, reconnects cleanly after transient
/// drops, and formats `app_not_running` into a localized message naming the
/// remote computer without touching Channel 2 file access.
pub struct LazyRemoteAgentSessionPort {
    hosts: Arc<Hosts>,
    folder_id: String,
    device_name: String,
    cached: Mutex<Option<Arc<RemoteAgentSessionPort>>>,
}

impl LazyRemoteAgentSessionPort {
    pub fn new(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self {
            hosts,
            folder_id,
            device_name,
            cached: Mutex::new(None),
        }
    }

    fn run_async<F, T>(&self, future: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
            Err(_) => runtime().block_on(future),
        }
    }

    fn port(&self) -> Result<Arc<RemoteAgentSessionPort>, SessionPortError> {
        if let Some(port) = self.cached.lock().unwrap().clone() {
            return Ok(port);
        }
        let hosts = self.hosts.clone();
        let folder_id = self.folder_id.clone();
        let opened = self.run_async(async move { hosts.agent_session_port(&folder_id).await });
        match opened {
            Ok(port) => {
                let port = Arc::new(port);
                *self.cached.lock().unwrap() = Some(port.clone());
                Ok(port)
            }
            Err(err) => Err(self.map_host_error(err)),
        }
    }

    fn map_host_error(&self, err: crate::workspace::hosts::lines::HostError) -> SessionPortError {
        if err.code == "app_not_running" {
            return self.localized_app_not_running();
        }
        if err.status == 401 || err.status == 403 || err.code == "folder_unavailable" {
            return SessionPortError::new(
                SessionPortErrorCode::PermissionDenied,
                crate::localization::t("hosts.folder.denied"),
                false,
            );
        }
        if matches!(
            err.code.as_str(),
            "device_offline" | "device_disconnected" | "device_timeout" | "network_unavailable"
        ) || err.status == 0
        {
            return SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                crate::localization::tf(
                    "hosts.folder.offline",
                    &[("computer", self.device_name.clone().into())],
                ),
                true,
            );
        }
        SessionPortError::unavailable(err.code)
    }

    fn localized_app_not_running(&self) -> SessionPortError {
        SessionPortError::new(
            SessionPortErrorCode::AppNotRunning,
            crate::localization::tf(
                "hosts.agent.appNotRunning",
                &[("computer", self.device_name.clone().into())],
            ),
            true,
        )
    }

    fn map_port_error(&self, err: SessionPortError) -> SessionPortError {
        if matches!(
            err.code,
            SessionPortErrorCode::Unavailable | SessionPortErrorCode::AppNotRunning
        ) {
            *self.cached.lock().unwrap() = None;
        }
        if err.code == SessionPortErrorCode::AppNotRunning {
            return self.localized_app_not_running();
        }
        err
    }

    fn with_port<T>(
        &self,
        f: impl FnOnce(&RemoteAgentSessionPort) -> Result<T, SessionPortError>,
    ) -> Result<T, SessionPortError> {
        let port = self.port()?;
        f(&port).map_err(|err| self.map_port_error(err))
    }
}

impl AgentSessionPort for LazyRemoteAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.port()
            .map(|p| p.capabilities())
            .unwrap_or_else(|_| MachineCapabilities::remote_host(Vec::new()))
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_port(|p| p.list_sessions(limit))
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        self.with_port(|p| p.get_runs(session_id))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        self.with_port(|p| p.submit(turn))
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        self.with_port(|p| p.receipt(request_id))
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.with_port(|p| p.poll_events(run_id, after_seq))
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        self.with_port(|p| p.control(run_id, action))
    }
}
