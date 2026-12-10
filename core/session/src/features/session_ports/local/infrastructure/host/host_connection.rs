//! A window's connection to the computer's Host process over the local
//! Host endpoint (the platform's user-private local IPC): the Host
//! protocol's client half.
//!
//! The greeting finishes before `connect` returns (a window either reaches
//! the Host or falls back to its own engine before it shows anything); one
//! thread then reads answers and session frames and writes requests in
//! order. Answers are read into the contract's types as they arrive, so the
//! window only ever sees typed replies and frames.
use super::agent_host_client::{AgentHostLink, PendingReply};
use crate::agent::contract::dto::OperationFailure;
use crate::agent::contract::host_protocol::{
    ClientHello, ClientMessage, HOST_PROTOCOL_VERSION, HostMessage, HostRefusal, HostWelcome,
    LOCAL_HOST_SOCKET, MAX_LINE_BYTES, MIN_HOST_PROTOCOL_VERSION, decode_line, encode_line,
    local_host_paths, read_frame, read_reply, request_message,
};
use crate::agent::contract::protocol::{
    AgentEvent, AgentOperation, AgentReply, AgentRequest, EventSink, ResponseError,
};
use crate::platform::local_ipc;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

/// How long the greeting may take before the Host counts as not running.
const GREETING_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a window could not reach the Host.
#[derive(Debug)]
pub enum HostConnectError {
    /// No Host answers on this data directory (no token, no endpoint, or
    /// nobody listening): use the in-process engine instead.
    NotRunning(String),
    /// The Host turned the greeting away.
    Refused(HostRefusal),
    /// The Host answered something that is not the protocol.
    Protocol(String),
}

impl std::fmt::Display for HostConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunning(reason) => write!(f, "The PuppyOne Host is not running: {reason}"),
            Self::Refused(refusal) => f.write_str(&refusal.message),
            Self::Protocol(reason) => write!(f, "The PuppyOne Host answered oddly: {reason}"),
        }
    }
}

impl std::error::Error for HostConnectError {}

/// Requests waiting for their answer, with the operation that reads it.
type Pending = Arc<Mutex<HashMap<u64, (AgentOperation, oneshot::Sender<AgentReply>)>>>;
type Frames = Arc<Mutex<Option<EventSink>>>;

struct Inner {
    welcome: HostWelcome,
    outgoing: mpsc::UnboundedSender<ClientMessage>,
    pending: Pending,
    frames: Frames,
    next_id: AtomicU64,
}

/// One connection to the Host. Clones share it; the last one to go says
/// goodbye. Running turns carry on in the Host either way.
#[derive(Clone)]
pub struct HostConnection(Arc<Inner>);

impl HostConnection {
    /// Greets the Host serving `data_dir` as `client`.
    pub fn connect(data_dir: &Path, client: &str) -> Result<Self, HostConnectError> {
        let token = std::fs::read_to_string(local_host_paths(data_dir).token)
            .map_err(|error| HostConnectError::NotRunning(error.to_string()))?;
        let endpoint = local_ipc::named_endpoint_path(data_dir, LOCAL_HOST_SOCKET);
        let hello = ClientMessage::Hello(ClientHello {
            protocol_version: HOST_PROTOCOL_VERSION,
            min_protocol_version: MIN_HOST_PROTOCOL_VERSION,
            client: client.to_string(),
            token: token.trim().to_string(),
        });

        let (outgoing, queue) = mpsc::unbounded_channel::<ClientMessage>();
        let pending: Pending = Arc::default();
        let frames: Frames = Arc::default();
        let (thread_pending, thread_frames) = (pending.clone(), frames.clone());
        let (greeted, greeting) =
            std::sync::mpsc::channel::<Result<HostWelcome, HostConnectError>>();
        std::thread::Builder::new()
            .name("puppyone-host-connection".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = greeted.send(Err(HostConnectError::Protocol(error.to_string())));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let greeting =
                        tokio::time::timeout(GREETING_TIMEOUT, greet(&endpoint, &hello)).await;
                    let (welcome, lines, write) = match greeting {
                        Ok(Ok(greeted)) => greeted,
                        Ok(Err(error)) => {
                            let _ = greeted.send(Err(error));
                            return;
                        }
                        Err(_) => {
                            let _ = greeted.send(Err(HostConnectError::NotRunning(
                                "The Host did not answer the greeting in time.".into(),
                            )));
                            return;
                        }
                    };
                    if greeted.send(Ok(welcome)).is_err() {
                        return;
                    }
                    run_connection(lines, write, queue, thread_pending, thread_frames).await;
                });
            })
            .map_err(|error| HostConnectError::Protocol(error.to_string()))?;
        let welcome = greeting.recv().map_err(|_| {
            HostConnectError::NotRunning("The Host connection ended during the greeting.".into())
        })??;
        Ok(Self(Arc::new(Inner {
            welcome,
            outgoing,
            pending,
            frames,
            next_id: AtomicU64::new(0),
        })))
    }

/// The Host's answer to the greeting.
    pub fn welcome(&self) -> &HostWelcome {
        &self.0.welcome
    }

    /// The workspace roots this window has open.
    pub fn authorize_roots(&self, roots: Vec<String>) {
        let _ = self.0.outgoing.send(ClientMessage::AuthorizeRoots { roots });
    }

    /// Sends `request`: its typed answer, or why it failed.
    pub fn request(
        &self,
        request: AgentRequest,
    ) -> impl std::future::Future<Output = AgentReply> + Send + 'static {
        let operation = request.operation();
        let id = self.0.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let (reply, answer) = oneshot::channel();
        let sent = match request_message(id, &request) {
            Ok(message) => {
                if let Ok(mut pending) = self.0.pending.lock() {
                    pending.insert(id, (operation, reply));
                }
                self.0
                    .outgoing
                    .send(message)
                    .map_err(|_| failure("The connection to the PuppyOne Host is closed."))
            }
            Err(error) => Err(failure(&error.to_string())),
        };
        let pending = self.0.pending.clone();
        async move {
            if let Err(failure) = sent {
                if let Ok(mut pending) = pending.lock() {
                    pending.remove(&id);
                }
                return Err(failure);
            }
            answer
                .await
                .unwrap_or_else(|_| Err(failure("The PuppyOne Host closed the connection.")))
        }
    }

    /// Says goodbye now (the other clones stop working too).
    pub fn close(&self) {
        let _ = self.0.outgoing.send(ClientMessage::Goodbye);
    }
}

impl AgentHostLink for HostConnection {
    fn open_window(&self, _window: u64, sink: EventSink) {
        if let Ok(mut frames) = self.0.frames.lock() {
            *frames = Some(sink);
        }
    }

    fn request(&self, _window: u64, request: AgentRequest) -> PendingReply {
        Box::pin(HostConnection::request(self, request))
    }

    /// The connection is the window: it closes when its last clone goes.
    fn close_window(&self, _window: u64) {}
}

/// Connects, says hello and reads the Host's answer.
async fn greet(
    endpoint: &Path,
    hello: &ClientMessage,
) -> Result<
    (
        HostWelcome,
        BufReader<tokio::io::ReadHalf<local_ipc::Stream>>,
        tokio::io::WriteHalf<local_ipc::Stream>,
    ),
    HostConnectError,
> {
    let protocol = |error: &dyn std::fmt::Display| HostConnectError::Protocol(error.to_string());
    let not_running = |error: std::io::Error| HostConnectError::NotRunning(error.to_string());
    let stream = local_ipc::connect(endpoint).await.map_err(not_running)?;
    let (read, mut write) = tokio::io::split(stream);
    let line = encode_line(hello).map_err(|e| protocol(&e))?;
    write.write_all(&line).await.map_err(not_running)?;
    let mut lines = BufReader::new(read);
    let Some(line) = read_line(&mut lines).await.map_err(not_running)? else {
        return Err(HostConnectError::NotRunning(
            "The Host closed the connection during the greeting.".into(),
        ));
    };
    match decode_line::<HostMessage>(&line).map_err(|e| protocol(&e))? {
        HostMessage::Welcome(welcome) => Ok((welcome, lines, write)),
        HostMessage::Refused(refusal) => Err(HostConnectError::Refused(refusal)),
        other => Err(protocol(&format!("{other:?}"))),
    }
}

/// The next line, `None` at the end of the stream; a line over the
/// protocol's limit is an error.
async fn read_line(lines: &mut (impl AsyncBufRead + Unpin)) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let available = lines.fill_buf().await?;
        if available.is_empty() {
            return Ok(None);
        }
        let (taken, done) = match available.iter().position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (available.len(), false),
        };
        line.extend_from_slice(&available[..taken]);
        lines.consume(taken);
        if line.len() > MAX_LINE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Host protocol line too large",
            ));
        }
        if done {
            return Ok(Some(line));
        }
    }
}

async fn run_connection(
    mut lines: impl AsyncBufRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    mut queue: mpsc::UnboundedReceiver<ClientMessage>,
    pending: Pending,
    frames: Frames,
) {
    let writer = async move {
        while let Some(message) = queue.recv().await {
            let goodbye = matches!(message, ClientMessage::Goodbye);
            let Ok(line) = encode_line(&message) else {
                continue;
            };
            if write.write_all(&line).await.is_err() || goodbye {
                break;
            }
        }
        // Every clone is gone (or said goodbye): leave politely.
        if let Ok(line) = encode_line(&ClientMessage::Goodbye) {
            let _ = write.write_all(&line).await;
        }
        let _ = write.shutdown().await;
    };
    let reader = async move {
        while let Ok(Some(line)) = read_line(&mut lines).await {
            let Ok(message) = decode_line::<HostMessage>(&line) else {
                continue;
            };
            match message {
                HostMessage::Reply { id, payload } => {
                    let waiting = pending.lock().ok().and_then(|mut p| p.remove(&id));
                    if let Some((operation, waiting)) = waiting {
                        let reply = read_reply(operation, &payload).map_err(|error| match error {
                            ResponseError::Failed(failure) => *failure,
                            ResponseError::Invalid(message) => self::failure(&message),
                        });
                        let _ = waiting.send(reply);
                    }
                }
                HostMessage::Frame { frame, .. } => {
                    if let Ok(frames) = frames.lock()
                        && let Some(sink) = frames.as_ref()
                    {
                        sink(AgentEvent::SessionFrame(read_frame(&frame)));
                    }
                }
                HostMessage::SessionStatus { .. }
                | HostMessage::Welcome(_)
                | HostMessage::Refused(_) => {}
            }
        }
        // Whatever is still waiting fails now.
        if let Ok(mut pending) = pending.lock() {
            pending.clear();
        }
    };
    // The connection ends when the Host hangs up or this side says goodbye.
    tokio::select! {
        _ = reader => {}
        _ = writer => {}
    }
}

fn failure(message: &str) -> OperationFailure {
    OperationFailure {
        schema_version: 1,
        code: "AGENT_OPERATION_FAILED".into(),
        message: message.into(),
        ..OperationFailure::default()
    }
}
