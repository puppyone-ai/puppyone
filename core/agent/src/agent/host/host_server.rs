//! The Host protocol's local server: the Agent host serving the windows on
//! this computer over a socket in the app's data directory.
//!
//! A connection greets with its token, then sends requests that the engine
//! answers in their transport form. Every session a connection creates is
//! owned by the Host itself (one principal for the whole computer), not by
//! the connection, so a turn keeps running when its window goes away and
//! any later connection finds it. A connection holds only its own feed
//! subscriptions: the engine routes each session frame to the connection
//! that attached, and closing the connection releases its subscriptions.
use crate::agent::contract::dto::OperationFailure;
use crate::agent::contract::host_protocol::{
    ClientHello, ClientMessage, HostCapability, HostIdentity, HostMessage, LocalHostPaths,
    MAX_LINE_BYTES, decode_line, encode_line, failure_payload, local_host_paths, negotiate,
};
use crate::agent::contract::protocol::AgentOperation;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::host::agent_host::AgentHostHandle;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};

/// The engine window that owns every session the local Host's connections
/// create ("POLH"); it stays open while the server runs.
pub const LOCAL_HOST_PRINCIPAL_WINDOW: u64 = 0x504f_4c48_0000;

/// Operations a connection runs as itself: its feed subscriptions. Every
/// other operation runs as the Host principal.
const CONNECTION_OPERATIONS: &[AgentOperation] = &[
    AgentOperation::AttachSession,
    AgentOperation::AcknowledgeFeed,
    AgentOperation::ReadFeedWatermark,
    AgentOperation::DetachFeed,
];

/// The local Host server before it listens.
pub struct HostServer {
    handle: AgentHostHandle,
    host_version: String,
}

/// A listening Host server. Stopping it (or dropping it) closes the socket
/// and removes the socket and token files; the engine keeps running.
pub struct ServingHost {
    paths: LocalHostPaths,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What every connection shares.
struct Shared {
    handle: AgentHostHandle,
    identity: HostIdentity,
    next_window: AtomicU64,
    /// Each open connection's roots; the principal may use their union.
    roots: Mutex<std::collections::HashMap<u64, HashSet<String>>>,
}

impl HostServer {
    pub fn new(handle: AgentHostHandle, host_version: &str) -> Self {
        Self {
            handle,
            host_version: host_version.to_string(),
        }
    }

    /// Listens on `data_dir`'s Host socket. Refuses when another Host is
    /// already answering there; a stale socket left by a crash is replaced.
    pub fn listen(self, data_dir: &Path) -> AgentResult<ServingHost> {
        let paths = local_host_paths(data_dir);
        std::fs::create_dir_all(data_dir).map_err(io_error)?;
        if paths.socket.exists() {
            if std::os::unix::net::UnixStream::connect(&paths.socket).is_ok() {
                return Err(AgentError::new(
                    "Another PuppyOne Host is already running for this data directory.",
                ));
            }
            std::fs::remove_file(&paths.socket).map_err(io_error)?;
        }
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        write_private(&paths.token, token.as_bytes())?;
        let listener = std::os::unix::net::UnixListener::bind(&paths.socket).map_err(io_error)?;
        set_private(&paths.socket)?;
        listener.set_nonblocking(true).map_err(io_error)?;

        let handle = self.handle;
        handle.open_transport_window(LOCAL_HOST_PRINCIPAL_WINDOW, Box::new(|_| {}));
        let shared = Arc::new(Shared {
            handle,
            identity: HostIdentity {
                host_version: self.host_version,
                token,
                operations: AgentOperation::MAIN.to_vec(),
                capabilities: vec![HostCapability::SessionFrames],
            },
            next_window: AtomicU64::new(LOCAL_HOST_PRINCIPAL_WINDOW + 1),
            roots: Mutex::default(),
        });
        let (stop, stopped) = oneshot::channel::<()>();
        let (ready, started) = std::sync::mpsc::channel::<AgentResult<()>>();
        let thread = std::thread::Builder::new()
            .name("puppyone-host-server".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready.send(Err(io_error(error)));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let listener = match tokio::net::UnixListener::from_std(listener) {
                        Ok(listener) => listener,
                        Err(error) => {
                            let _ = ready.send(Err(io_error(error)));
                            return;
                        }
                    };
                    let _ = ready.send(Ok(()));
                    let mut stopped = stopped;
                    let mut connections = tokio::task::JoinSet::new();
                    loop {
                        tokio::select! {
                            _ = &mut stopped => break,
                            accepted = listener.accept() => match accepted {
                                Ok((stream, _)) => {
                                    connections.spawn(serve_connection(shared.clone(), stream));
                                }
                                Err(error) => {
                                    po_platform::diagnosticln!("PuppyOne Host could not accept a connection: {error}");
                                }
                            },
                        }
                    }
                    connections.shutdown().await;
                });
            })
            .map_err(io_error)?;
        started
            .recv()
            .map_err(|_| AgentError::new("The PuppyOne Host server did not start."))??;
        Ok(ServingHost {
            paths,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl ServingHost {
    /// Where this server listens.
    pub fn paths(&self) -> &LocalHostPaths {
        &self.paths
    }

    /// Closes the socket, ends every connection and removes the files.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.paths.socket);
        let _ = std::fs::remove_file(&self.paths.token);
    }
}

impl Drop for ServingHost {
    fn drop(&mut self) {
        self.shut_down();
    }
}

async fn serve_connection(shared: Arc<Shared>, stream: UnixStream) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read);
    let Some(hello) = read_message::<ClientMessage>(&mut lines).await else {
        return;
    };
    let ClientMessage::Hello(hello) = hello else {
        return;
    };
    let welcome = match greet(&hello, &shared.identity) {
        Ok(welcome) => welcome,
        Err(refusal) => {
            if let Ok(line) = encode_line(&refusal) {
                let _ = write.write_all(&line).await;
            }
            return;
        }
    };
    let Ok(line) = encode_line(&welcome) else {
        return;
    };
    if write.write_all(&line).await.is_err() {
        return;
    }

    // One writer: replies and frames leave in the order they were queued.
    let (outgoing, mut queue) = mpsc::unbounded_channel::<HostMessage>();
    let writer = tokio::spawn(async move {
        while let Some(message) = queue.recv().await {
            let Ok(line) = encode_line(&message) else {
                continue;
            };
            if write.write_all(&line).await.is_err() {
                break;
            }
        }
    });

    let window = shared.next_window.fetch_add(1, Ordering::SeqCst);
    let sequence = Arc::new(AtomicU64::new(0));
    {
        let outgoing = outgoing.clone();
        let sequence = sequence.clone();
        shared.handle.open_transport_window(
            window,
            Box::new(move |frame| {
                let sequence = sequence.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = outgoing.send(HostMessage::Frame { sequence, frame });
            }),
        );
    }
    shared.handle.configure_remote_guest(window, Vec::<String>::new());

    while let Some(message) = read_message::<ClientMessage>(&mut lines).await {
        match message {
            ClientMessage::Hello(_) => {}
            ClientMessage::Goodbye => break,
            ClientMessage::AuthorizeRoots { roots } => {
                shared.handle.configure_remote_guest(window, roots.clone());
                authorize_principal(&shared, window, Some(roots));
            }
            ClientMessage::Request {
                id,
                channel,
                payload,
            } => {
                let reply = outgoing.clone();
                let answer = request(&shared, window, &channel, payload);
                tokio::spawn(async move {
                    let payload = answer.await;
                    let _ = reply.send(HostMessage::Reply { id, payload });
                });
            }
        }
    }

    authorize_principal(&shared, window, None);
    shared.handle.close_window(window);
    drop(outgoing);
    let _ = writer.await;
}

fn greet(hello: &ClientHello, identity: &HostIdentity) -> Result<HostMessage, HostMessage> {
    negotiate(hello, identity)
        .map(HostMessage::Welcome)
        .map_err(HostMessage::Refused)
}

/// Runs one request: feed operations as the connection, the rest as the
/// Host principal.
fn request(
    shared: &Shared,
    window: u64,
    channel: &str,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send>> {
    let Some(operation) = AgentOperation::from_channel(channel)
        .filter(|operation| AgentOperation::MAIN.contains(operation))
    else {
        let failure = failure_payload(&protocol_failure(format!(
            "{channel} is not served by the Agent host."
        )));
        return Box::pin(async move { failure });
    };
    let as_window = if CONNECTION_OPERATIONS.contains(&operation) {
        window
    } else {
        LOCAL_HOST_PRINCIPAL_WINDOW
    };
    Box::pin(shared.handle.request_transport(as_window, operation, payload))
}

/// Records (or forgets) `window`'s roots and lets the principal use every
/// open connection's roots.
fn authorize_principal(shared: &Shared, window: u64, roots: Option<Vec<String>>) {
    let union: HashSet<String> = {
        let Ok(mut all) = shared.roots.lock() else {
            return;
        };
        match roots {
            Some(roots) => {
                all.insert(window, roots.into_iter().collect());
            }
            None => {
                all.remove(&window);
            }
        }
        all.values().flatten().cloned().collect()
    };
    shared
        .handle
        .authorize_roots(LOCAL_HOST_PRINCIPAL_WINDOW, union);
}

/// The next message, or `None` when the connection ends or breaks the
/// protocol (a malformed or oversized line ends the connection).
async fn read_message<T: serde::de::DeserializeOwned>(
    lines: &mut BufReader<tokio::net::unix::OwnedReadHalf>,
) -> Option<T> {
    let mut line = Vec::new();
    loop {
        let available = match lines.fill_buf().await {
            Ok(available) => available,
            Err(_) => return None,
        };
        if available.is_empty() {
            return None;
        }
        let (taken, done) = match available.iter().position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (available.len(), false),
        };
        line.extend_from_slice(&available[..taken]);
        lines.consume(taken);
        if line.len() > MAX_LINE_BYTES {
            return None;
        }
        if done {
            break;
        }
    }
    match decode_line(&line) {
        Ok(message) => Some(message),
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host dropped a connection: {error}");
            None
        }
    }
}

fn protocol_failure(message: String) -> OperationFailure {
    OperationFailure {
        schema_version: 1,
        code: "AGENT_OPERATION_FAILED".into(),
        message,
        ..OperationFailure::default()
    }
}

fn io_error(error: impl std::fmt::Display) -> AgentError {
    AgentError::new(error.to_string())
}

/// Writes `bytes` to `path` readable by this user only, replacing it
/// atomically.
fn write_private(path: &Path, bytes: &[u8]) -> AgentResult<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let staging = path.with_extension("token.tmp");
    let _ = std::fs::remove_file(&staging);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staging)
        .map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    std::fs::rename(&staging, path).map_err(io_error)
}

fn set_private(path: &Path) -> AgentResult<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io_error)
}
