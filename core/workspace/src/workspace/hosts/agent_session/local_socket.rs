//! Local Unix-socket (and Windows loopback) transport for Channel 1
//! (`puppyone-agent-session`), serving the exact same wire protocol and
//! [`Channel1Handler`] as remote SSH connections.
//!
//! Security model (mirroring `workspace::hosts::control` and `bridge`):
//! - Private `0700` directory, `0600` socket (`channel1.sock`), and `0600`
//!   per-launch random 32-byte token (`channel1.token`) written only after the
//!   listener is bound.
//! - Every client presents `LocalHello` with the token and target `folder_id`;
//!   token verification runs in constant time and `allow(Capability::Agent)` is
//!   re-checked on every request and push event.
use super::client::RemoteAgentSessionClient;
use super::protocol::{AGENT_SESSION_PROTOCOL_VERSION, AGENT_SESSION_V2_OPS};
use super::server::{Channel1Handler, RootResolver};
use crate::agent::contract::session_port::SessionPortError;
use crate::platform::{fs as platform_fs, local_ipc};
use crate::workspace::hosts::identity::save_private;
use crate::workspace::hosts::lines::Allow;
use crate::workspace::hosts::protocol::Capability;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf},
    sync::watch,
    task::JoinHandle,
};

pub const LOCAL_CHANNEL1_SOCKET: &str = "channel1.sock";
pub const LOCAL_CHANNEL1_TOKEN: &str = "channel1.token";

const HELLO_TYPE: &str = "channel1_local_hello";
const PROBE_FOLDER_ID: &str = "__probe__";
const MAX_HELLO_BYTES: usize = 16 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
const PROBE_HELLO_TIMEOUT: Duration = Duration::from_secs(1);

/// Handshake metadata returned by a local [`LocalChannel1Server`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalWelcome {
    pub machine_id: Option<uuid::Uuid>,
    pub protocol_version: u32,
    pub host_version: String,
    pub host_protocol: Option<u64>,
}

impl LocalWelcome {
    /// The shared service contract is independent of the UI release number.
    /// Pre-contract releases remain usable only by their exact build.
    pub fn compatible(&self, expected: &str) -> bool {
        match self.host_protocol {
            Some(version) => {
                version == super::super::control::HOST_PROTOCOL
                    && self.protocol_version == AGENT_SESSION_PROTOCOL_VERSION
            }
            None => !expected.trim().is_empty() && self.host_version.trim() == expected.trim(),
        }
    }
}

/// Local Channel 1 socket and token paths inside `dir`.
pub fn paths(dir: &Path) -> (PathBuf, PathBuf) {
    (
        local_ipc::named_endpoint_path(dir, LOCAL_CHANNEL1_SOCKET),
        dir.join(LOCAL_CHANNEL1_TOKEN),
    )
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalHello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
    folder_id: String,
}

/// Async stream replaying buffered prefix bytes read during handshake before
/// delegating to `inner`.
struct PrefixedStream<S> {
    prefix: Vec<u8>,
    pos: usize,
    inner: S,
}

impl<S> PrefixedStream<S> {
    fn new(prefix: Vec<u8>, inner: S) -> Self {
        Self {
            prefix,
            pos: 0,
            inner,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for PrefixedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.pos < self.prefix.len() {
            let remaining = self.prefix.len() - self.pos;
            let count = remaining.min(buf.remaining());
            buf.put_slice(&self.prefix[self.pos..self.pos + count]);
            self.pos += count;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        bytes,
    ))
}

async fn wait_shutdown(shutdown: &mut watch::Receiver<bool>) {
    if *shutdown.borrow() {
        return;
    }
    while shutdown.changed().await.is_ok() {
        if *shutdown.borrow() {
            return;
        }
    }
}

/// Running local Unix-socket server serving Channel 1 over `local_ipc`.
///
/// Stopping (or dropping) closes the listener and removes the socket and token
/// files.
pub struct LocalChannel1Server {
    socket: PathBuf,
    token_file: PathBuf,
    shutdown: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl LocalChannel1Server {
    /// Binds the local Channel 1 endpoint under `dir`, writes the `0600` token,
    /// and starts serving connections using `service`.
    pub async fn bind(
        dir: PathBuf,
        service: Arc<dyn Channel1Handler>,
        resolve_root: RootResolver,
        allow: Allow,
    ) -> io::Result<Self> {
        Self::bind_with_version(
            dir,
            env!("CARGO_PKG_VERSION").to_owned(),
            service,
            resolve_root,
            allow,
        )
        .await
    }

    /// Binds the local Channel 1 endpoint under `dir`, advertising `host_version`
    /// in the `welcome` handshake so local desktop windows can verify build parity.
    pub async fn bind_with_version(
        dir: PathBuf,
        host_version: String,
        service: Arc<dyn Channel1Handler>,
        resolve_root: RootResolver,
        allow: Allow,
    ) -> io::Result<Self> {
        Self::bind_for_machine(dir, host_version, None, service, resolve_root, allow).await
    }

    /// A personal desktop advertises the same profile on control and Agent
    /// IPC. Headless and legacy servers can omit the private profile ID.
    pub async fn bind_for_machine(
        dir: PathBuf,
        host_version: String,
        machine_id: Option<uuid::Uuid>,
        service: Arc<dyn Channel1Handler>,
        resolve_root: RootResolver,
        allow: Allow,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let _ = platform_fs::set_private_dir_permissions(&dir);
        let (socket, token_file) = paths(&dir);
        // Single-instance guard: never replace a live Host already serving
        // this data directory (and leave its socket & token intact).
        if socket.exists() && probe_local_socket_version(&dir).await.is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another PuppyOne Host is already serving this data directory",
            ));
        }
        let token = generate_token()?;
        let listener = local_ipc::Listener::bind(&socket).await?;
        save_private(&token_file, token.as_bytes()).map_err(io::Error::other)?;

        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let sock_cleanup = socket.clone();
        let tok_cleanup = token_file.clone();
        let host_version = Arc::new(host_version);
        let task = tokio::spawn(async move {
            loop {
                let mut stream = tokio::select! {
                    _ = wait_shutdown(&mut shutdown_rx) => break,
                    accepted = listener.accept() => match accepted {
                        Ok(stream) => stream,
                        Err(_) => break,
                    },
                };
                let service = service.clone();
                let resolve_root = resolve_root.clone();
                let allow = allow.clone();
                let token = token.clone();
                let host_version = host_version.clone();
                let mut conn_shutdown = shutdown_rx.clone();
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut reader = BufReader::new(&mut stream);
                    let read =
                        tokio::time::timeout(HELLO_TIMEOUT, reader.read_until(b'\n', &mut raw))
                            .await;
                    let rest = reader.buffer().to_vec();
                    drop(reader);
                    if !matches!(read, Ok(Ok(n)) if n > 0 && n <= MAX_HELLO_BYTES) {
                        return;
                    }
                    let Ok(hello) = serde_json::from_slice::<LocalHello>(&raw) else {
                        return;
                    };
                    if hello.kind != HELLO_TYPE
                        || !constant_time_eq(&hello.token, &token)
                        || hello.folder_id.trim().is_empty()
                    {
                        return;
                    }
                    if !allow(Capability::Agent) {
                        let _ = stream
                            .write_all(b"{\"type\":\"reject\",\"code\":\"permission_denied\"}\n")
                            .await;
                        let _ = stream.flush().await;
                        return;
                    }
                    let mut welcome = serde_json::to_string(&serde_json::json!({
                        "type": "welcome",
                        "protocolVersion": AGENT_SESSION_PROTOCOL_VERSION,
                        "hostVersion": host_version.as_str(),
                        "machineId": machine_id,
                        "hostProtocol": super::super::control::HOST_PROTOCOL,
                    }))
                    .unwrap_or_else(|_| {
                        format!(
                            "{{\"type\":\"welcome\",\"protocolVersion\":{AGENT_SESSION_PROTOCOL_VERSION}}}"
                        )
                    });
                    welcome.push('\n');
                    if stream.write_all(welcome.as_bytes()).await.is_err()
                        || stream.flush().await.is_err()
                    {
                        return;
                    }
                    if hello.folder_id == PROBE_FOLDER_ID {
                        let _ = stream.shutdown().await;
                        return;
                    }
                    let prefixed = PrefixedStream::new(rest, stream);
                    tokio::select! {
                        _ = super::server::serve(
                            prefixed,
                            service,
                            hello.folder_id,
                            resolve_root,
                            allow,
                        ) => {}
                        _ = wait_shutdown(&mut conn_shutdown) => {}
                    }
                });
            }
            let _ = std::fs::remove_file(&sock_cleanup);
            let _ = std::fs::remove_file(&tok_cleanup);
        });

        Ok(Self {
            socket,
            token_file,
            shutdown,
            task: Some(task),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    pub fn token_path(&self) -> &Path {
        &self.token_file
    }

    /// Gracefully stops the listener and awaits cleanup.
    pub async fn stop(mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(&self.token_file);
    }
}

impl Drop for LocalChannel1Server {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(&self.token_file);
    }
}

/// Connects a Channel 1 [`RemoteAgentSessionClient`] to a local
/// [`LocalChannel1Server`] listening under `dir`.
pub async fn connect_local_socket(
    dir: &Path,
    folder_id: &str,
) -> Result<RemoteAgentSessionClient, SessionPortError> {
    connect_local_socket_with_welcome(dir, folder_id)
        .await
        .map(|(client, _)| client)
}

/// Probes the local Channel 1 server under `dir` and returns its
/// [`LocalWelcome`] metadata without opening a folder session.
pub async fn probe_local_socket_version(dir: &Path) -> Result<LocalWelcome, SessionPortError> {
    connect_local_socket_with_timeouts(
        dir,
        PROBE_FOLDER_ID,
        PROBE_CONNECT_TIMEOUT,
        PROBE_HELLO_TIMEOUT,
    )
    .await
    .map(|(_, welcome)| welcome)
}

/// Connects a Channel 1 [`RemoteAgentSessionClient`] to a local
/// [`LocalChannel1Server`] listening under `dir` and returns both the client
/// and its [`LocalWelcome`] handshake metadata.
pub async fn connect_local_socket_with_welcome(
    dir: &Path,
    folder_id: &str,
) -> Result<(RemoteAgentSessionClient, LocalWelcome), SessionPortError> {
    connect_local_socket_with_timeouts(dir, folder_id, CONNECT_TIMEOUT, HELLO_TIMEOUT).await
}

async fn connect_local_socket_with_timeouts(
    dir: &Path,
    folder_id: &str,
    connect_timeout: Duration,
    hello_timeout: Duration,
) -> Result<(RemoteAgentSessionClient, LocalWelcome), SessionPortError> {
    let (socket, token_file) = paths(dir);
    let token = std::fs::read_to_string(&token_file)
        .map_err(|_| SessionPortError::unavailable("Local Host Channel 1 token is unavailable."))?;
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err(SessionPortError::unavailable(
            "Local Host Channel 1 token is empty.",
        ));
    }
    let mut stream = tokio::time::timeout(connect_timeout, local_ipc::connect(&socket))
        .await
        .map_err(|_| SessionPortError::unavailable("Timed out connecting to local Channel 1."))?
        .map_err(|err| {
            SessionPortError::unavailable(format!("Unable to connect to local Channel 1: {err}"))
        })?;

    let hello = LocalHello {
        kind: HELLO_TYPE.into(),
        token,
        folder_id: folder_id.to_owned(),
    };
    let mut line = serde_json::to_string(&hello)
        .map_err(|err| SessionPortError::invalid_input(err.to_string()))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .await
        .map_err(|_| SessionPortError::unavailable("Local Channel 1 closed during hello."))?;
    stream
        .flush()
        .await
        .map_err(|_| SessionPortError::unavailable("Local Channel 1 closed during hello."))?;

    let mut reply_raw = Vec::new();
    let mut reader = BufReader::new(&mut stream);
    let read = tokio::time::timeout(hello_timeout, reader.read_until(b'\n', &mut reply_raw)).await;
    let rest = reader.buffer().to_vec();
    drop(reader);
    if !matches!(read, Ok(Ok(n)) if n > 0 && n <= 4096) {
        return Err(SessionPortError::unavailable(
            "Local Host Channel 1 closed before welcome.",
        ));
    }
    let reply: Value = serde_json::from_slice(&reply_raw).map_err(|_| {
        SessionPortError::unavailable("Local Host Channel 1 returned malformed handshake reply.")
    })?;
    match reply["type"].as_str() {
        Some("welcome") => {
            let machine_id = if reply["machineId"].is_null() {
                None
            } else {
                Some(
                    serde_json::from_value::<uuid::Uuid>(reply["machineId"].clone())
                        .ok()
                        .filter(|id| crate::platform::paths::verify_host_machine(dir, *id))
                        .ok_or_else(|| {
                            SessionPortError::unavailable("Local Host profile changed.")
                        })?,
                )
            };
            let welcome = LocalWelcome {
                machine_id,
                host_protocol: reply.get("hostProtocol").map(|v| v.as_u64().unwrap_or(0)),
                protocol_version: reply["protocolVersion"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(AGENT_SESSION_PROTOCOL_VERSION),
                host_version: reply["hostVersion"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            };
            let prefixed = PrefixedStream::new(rest, stream);
            let mut client = RemoteAgentSessionClient::new(prefixed);
            if welcome.protocol_version >= AGENT_SESSION_PROTOCOL_VERSION {
                client = client.with_negotiated_protocol(
                    welcome.protocol_version,
                    AGENT_SESSION_V2_OPS
                        .iter()
                        .map(|op| (*op).to_owned())
                        .collect(),
                );
            }
            Ok((client, welcome))
        }
        Some("reject") if reply["code"].as_str() == Some("permission_denied") => {
            Err(SessionPortError::permission_denied(
                "folder.agent capability is revoked or unavailable.",
            ))
        }
        _ => Err(SessionPortError::unavailable(
            "Local Host Channel 1 refused connection.",
        )),
    }
}
