//! A window's connection to the computer's Host process over the local
//! Host socket: the Host protocol's client half.
//!
//! The greeting is synchronous (a window either reaches the Host or falls
//! back to its own engine before it shows anything); after it, one thread
//! reads answers and session frames and writes requests in order.
use super::agent_host_client::{AgentHostLink, PendingReply};
use crate::agent::contract::dto::OperationFailure;
use crate::agent::contract::host_protocol::{
    ClientHello, ClientMessage, HOST_PROTOCOL_VERSION, HostMessage, HostRefusal, HostWelcome,
    MAX_LINE_BYTES, MIN_HOST_PROTOCOL_VERSION, decode_line, encode_line, local_host_paths,
    read_frame, read_reply, request_message,
};
use crate::agent::contract::protocol::{
    AgentEvent, AgentReply, AgentRequest, EventSink, ResponseError,
};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

/// How long the greeting may take before the Host counts as not running.
const GREETING_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a window could not reach the Host.
#[derive(Debug)]
pub enum HostConnectError {
    /// No Host answers on this data directory (no token, no socket, or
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

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;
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
        let paths = local_host_paths(data_dir);
        let token = std::fs::read_to_string(&paths.token)
            .map_err(|error| HostConnectError::NotRunning(error.to_string()))?;
        let mut stream = std::os::unix::net::UnixStream::connect(&paths.socket)
            .map_err(|error| HostConnectError::NotRunning(error.to_string()))?;
        let protocol = |error: &dyn std::fmt::Display| HostConnectError::Protocol(error.to_string());
        stream
            .set_read_timeout(Some(GREETING_TIMEOUT))
            .map_err(|e| protocol(&e))?;
        let hello = encode_line(&ClientMessage::Hello(ClientHello {
            protocol_version: HOST_PROTOCOL_VERSION,
            min_protocol_version: MIN_HOST_PROTOCOL_VERSION,
            client: client.to_string(),
            token: token.trim().to_string(),
        }))
        .map_err(|e| protocol(&e))?;
        stream.write_all(&hello).map_err(|error| {
            HostConnectError::NotRunning(error.to_string())
        })?;
        let line = read_greeting(&mut stream)?;
        let welcome = match decode_line::<HostMessage>(&line).map_err(|e| protocol(&e))? {
            HostMessage::Welcome(welcome) => welcome,
            HostMessage::Refused(refusal) => return Err(HostConnectError::Refused(refusal)),
            other => return Err(protocol(&format!("{other:?}"))),
        };
        stream.set_read_timeout(None).map_err(|e| protocol(&e))?;
        stream.set_nonblocking(true).map_err(|e| protocol(&e))?;

        let (outgoing, queue) = mpsc::unbounded_channel::<ClientMessage>();
        let pending: Pending = Arc::default();
        let frames: Frames = Arc::default();
        let (thread_pending, thread_frames) = (pending.clone(), frames.clone());
        std::thread::Builder::new()
            .name("puppyone-host-connection".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(run_connection(stream, queue, thread_pending, thread_frames));
            })
            .map_err(|e| protocol(&e))?;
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
                    pending.insert(id, reply);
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
            let payload = answer
                .await
                .map_err(|_| failure("The PuppyOne Host closed the connection."))?;
            read_reply(operation, &payload).map_err(|error| match error {
                ResponseError::Failed(failure) => *failure,
                ResponseError::Invalid(message) => self::failure(&message),
            })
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

/// Reads the greeting's answer byte by byte, so nothing after it is lost.
fn read_greeting(stream: &mut std::os::unix::net::UnixStream) -> Result<Vec<u8>, HostConnectError> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(HostConnectError::NotRunning(
                    "The Host closed the connection during the greeting.".into(),
                ));
            }
            Ok(_) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    return Ok(line);
                }
                if line.len() > MAX_LINE_BYTES {
                    return Err(HostConnectError::Protocol("greeting too large".into()));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(HostConnectError::NotRunning(error.to_string())),
        }
    }
}

async fn run_connection(
    stream: std::os::unix::net::UnixStream,
    mut queue: mpsc::UnboundedReceiver<ClientMessage>,
    pending: Pending,
    frames: Frames,
) {
    let Ok(stream) = tokio::net::UnixStream::from_std(stream) else {
        return;
    };
    let (read, mut write) = stream.into_split();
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
        let mut lines = BufReader::new(read);
        let mut line = Vec::new();
        loop {
            line.clear();
            match lines.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Ok(message) = decode_line::<HostMessage>(&line) else {
                continue;
            };
            match message {
                HostMessage::Reply { id, payload } => {
                    let waiting = pending.lock().ok().and_then(|mut p| p.remove(&id));
                    if let Some(waiting) = waiting {
                        let _ = waiting.send(payload);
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
