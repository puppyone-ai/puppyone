//! Local Unix-socket bridge forwarding Channel 1 (`puppyone-agent-session`)
//! from PuppyOne Host (`--puppyone-host`) to the running PuppyOne Window process.
//!
//! Security model (mirroring `workspace::hosts::control`):
//! - Private `0700` state directory, `0600` socket (`agent-bridge.sock`),
//!   and `0600` per-launch random token (`agent-bridge-token`) written only
//!   after the listener is bound.
//! - Every forwarded connection begins with a signed-by-token `BridgeHello`
//!   carrying `folder_id`, Host's authoritative `folder_root`, and granted
//!   `capabilities` (checked in constant time).
//! - Both ends refuse `$HOME` as an Agent workspace root and re-check consent;
//!   revoking `Capability::Agent` or unsharing the folder immediately closes
//!   the relayed stream.
//! - When no Window process is listening, Host returns structured
//!   [`SessionPortError::app_not_running`] (`app_not_running`) on Channel 1
//!   while Channel 2 (`puppyone-files`) keeps serving uninterrupted.
use super::protocol::{MAX_AGENT_SESSION_LINE_BYTES, WireRequest, WireResponse};
use super::server::{HostAgentSessionService, RootResolver};
use crate::agent::contract::session_port::SessionPortError;
use crate::platform::{fs as platform_fs, local_ipc};
use crate::workspace::hosts::identity::save_private;
use crate::workspace::hosts::lines::Allow;
use crate::workspace::hosts::protocol::Capability;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
};

pub const SOCKET_NAME: &str = "agent-bridge.sock";
pub const TOKEN_NAME: &str = "agent-bridge-token";

const HELLO_TYPE: &str = "agent_bridge_hello";
const MAX_HELLO_BYTES: usize = 16 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const CONSENT_POLL_INTERVAL: Duration = Duration::from_millis(150);

/// Local Unix socket and token paths inside `dir` (typically `host-service`).
pub fn paths(dir: &Path) -> (PathBuf, PathBuf) {
    (
        local_ipc::named_endpoint_path(dir, SOCKET_NAME),
        dir.join(TOKEN_NAME),
    )
}

/// Returns `true` when `path` resolves to the user's home directory (`$HOME`).
/// Sessions in `$HOME` are never exposed over Channel 1 (P6).
pub fn is_home_directory(path: &Path) -> bool {
    let home = crate::platform::paths::home_dir();
    if home.as_os_str().is_empty() {
        return false;
    }
    let home_canonical = crate::platform::paths::canonical_user_path(&home).unwrap_or(home.clone());
    let path_canonical =
        crate::platform::paths::canonical_user_path(path).unwrap_or_else(|_| path.to_path_buf());
    path == home || path_canonical == home_canonical
}

/// Window-side defense-in-depth authorization predicate for bridged Channel 1
/// connections: verifies `(folder_id, folder_root)` is currently shared with
/// `folder.agent` enabled and is not `$HOME`.
pub type BridgeAllow = Arc<dyn Fn(&str, &Path) -> bool + Send + Sync>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeHello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
    folder_id: String,
    folder_root: String,
    capabilities: Vec<Capability>,
}

/// Async stream replaying buffered prefix bytes before delegating to `inner`.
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
    a.len() == b.len()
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

/// Window-side local IPC server accepting Channel 1 connections forwarded from
/// `--puppyone-host` and serving them through the Window process's single
/// [`HostAgentSessionService`].
///
/// Cleans up `agent-bridge.sock` and `agent-bridge-token` when `shutdown`
/// becomes `true`.
pub async fn serve_window_bridge(
    dir: PathBuf,
    service: Arc<HostAgentSessionService>,
    allow: BridgeAllow,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    std::fs::create_dir_all(&dir)?;
    let _ = platform_fs::set_private_dir_permissions(&dir);
    let (socket, token_file) = paths(&dir);
    let token = generate_token()?;
    let listener = local_ipc::Listener::bind(&socket).await?;
    save_private(&token_file, token.as_bytes()).map_err(io::Error::other)?;

    loop {
        let mut stream = tokio::select! {
            _ = wait_shutdown(&mut shutdown) => break,
            accepted = listener.accept() => match accepted {
                Ok(stream) => stream,
                Err(_) => break,
            },
        };
        let service = service.clone();
        let allow = allow.clone();
        let token = token.clone();
        let mut conn_shutdown = shutdown.clone();
        tokio::spawn(async move {
            let mut raw = Vec::new();
            let mut reader = BufReader::new(&mut stream);
            let read =
                tokio::time::timeout(HELLO_TIMEOUT, reader.read_until(b'\n', &mut raw)).await;
            let rest = reader.buffer().to_vec();
            drop(reader);
            if !matches!(read, Ok(Ok(n)) if n > 0 && n <= MAX_HELLO_BYTES) {
                return;
            }
            let Ok(hello) = serde_json::from_slice::<BridgeHello>(&raw) else {
                return;
            };
            if hello.kind != HELLO_TYPE
                || !constant_time_eq(&hello.token, &token)
                || hello.folder_id.trim().is_empty()
                || !hello.capabilities.contains(&Capability::Agent)
            {
                return;
            }
            let folder_root = PathBuf::from(&hello.folder_root);
            if !folder_root.is_dir()
                || is_home_directory(&folder_root)
                || !allow(&hello.folder_id, &folder_root)
            {
                let _ = stream
                    .write_all(b"{\"type\":\"reject\",\"code\":\"permission_denied\"}\n")
                    .await;
                let _ = stream.flush().await;
                return;
            }
            if stream.write_all(b"{\"type\":\"welcome\"}\n").await.is_err()
                || stream.flush().await.is_err()
            {
                return;
            }

            let folder_id = hello.folder_id;
            let check_allow = {
                let allow = allow.clone();
                let folder_id = folder_id.clone();
                let folder_root = folder_root.clone();
                Arc::new(move || {
                    !is_home_directory(&folder_root) && allow(&folder_id, &folder_root)
                })
            };
            let cap_allow: Allow = {
                let check_allow = check_allow.clone();
                Arc::new(move |cap| cap == Capability::Agent && check_allow())
            };
            let resolve_root: RootResolver = {
                let check_allow = check_allow.clone();
                let expected_folder = folder_id.clone();
                let folder_root = folder_root.clone();
                Arc::new(move |fid| {
                    (fid == expected_folder && check_allow()).then(|| folder_root.clone())
                })
            };
            let prefixed = PrefixedStream::new(rest, stream);
            tokio::select! {
                _ = super::server::serve(prefixed, service, folder_id, resolve_root, cap_allow) => {}
                _ = wait_shutdown(&mut conn_shutdown) => {}
            }
        });
    }

    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(&token_file);
    Ok(())
}

enum BridgeConnectError {
    AppNotRunning,
    PermissionDenied,
}

async fn connect_bridge(
    dir: &Path,
    folder_id: &str,
    folder_root: &Path,
    capabilities: &[Capability],
) -> Result<(local_ipc::Stream, Vec<u8>), BridgeConnectError> {
    let (socket, token_file) = paths(dir);
    let token =
        std::fs::read_to_string(&token_file).map_err(|_| BridgeConnectError::AppNotRunning)?;
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err(BridgeConnectError::AppNotRunning);
    }
    let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, local_ipc::connect(&socket))
        .await
        .map_err(|_| BridgeConnectError::AppNotRunning)?
        .map_err(|_| BridgeConnectError::AppNotRunning)?;
    let hello = BridgeHello {
        kind: HELLO_TYPE.into(),
        token,
        folder_id: folder_id.to_owned(),
        folder_root: folder_root.to_string_lossy().into_owned(),
        capabilities: capabilities.to_vec(),
    };
    let mut line = serde_json::to_string(&hello).map_err(|_| BridgeConnectError::AppNotRunning)?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .await
        .map_err(|_| BridgeConnectError::AppNotRunning)?;
    stream
        .flush()
        .await
        .map_err(|_| BridgeConnectError::AppNotRunning)?;

    let mut reply_raw = Vec::new();
    let mut reader = BufReader::new(&mut stream);
    let read = tokio::time::timeout(HELLO_TIMEOUT, reader.read_until(b'\n', &mut reply_raw)).await;
    let rest = reader.buffer().to_vec();
    drop(reader);
    if !matches!(read, Ok(Ok(n)) if n > 0 && n <= 4096) {
        return Err(BridgeConnectError::AppNotRunning);
    }
    let reply: Value =
        serde_json::from_slice(&reply_raw).map_err(|_| BridgeConnectError::AppNotRunning)?;
    match reply["type"].as_str() {
        Some("welcome") => Ok((stream, rest)),
        Some("reject") if reply["code"].as_str() == Some("permission_denied") => {
            Err(BridgeConnectError::PermissionDenied)
        }
        _ => Err(BridgeConnectError::AppNotRunning),
    }
}

async fn wait_revoked(allow: &Allow) {
    let mut ticker = tokio::time::interval(CONSENT_POLL_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        if !allow(Capability::Agent) {
            return;
        }
    }
}

async fn next_wire_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Vec<u8>> {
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

/// Serves structured Channel 1 errors when the Window process is unavailable
/// (`app_not_running`) or refuses access, stopping immediately if consent is
/// revoked.
async fn serve_error_channel<S>(
    stream: S,
    allow: Allow,
    mut stop: watch::Receiver<bool>,
    error: SessionPortError,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    loop {
        let raw = tokio::select! {
            _ = wait_shutdown(&mut stop) => break,
            _ = wait_revoked(&allow) => break,
            line = next_wire_line(&mut reader) => match line {
                Some(raw) => raw,
                None => break,
            },
        };
        let Ok(frame) = serde_json::from_slice::<WireRequest>(&raw) else {
            break;
        };
        let (reply_err, should_close) = if !allow(Capability::Agent) {
            (
                SessionPortError::permission_denied(
                    "folder.agent capability is revoked or unavailable.",
                ),
                true,
            )
        } else {
            (error.clone(), false)
        };
        let reply = WireResponse {
            id: frame.id,
            result: None,
            error: Some(reply_err),
        };
        let Ok(mut text) = serde_json::to_string(&reply) else {
            break;
        };
        text.push('\n');
        if write.write_all(text.as_bytes()).await.is_err() || write.flush().await.is_err() {
            break;
        }
        if should_close {
            break;
        }
    }
    let _ = write.shutdown().await;
}

/// Host-side Channel 1 forwarder bridging one admitted SSH
/// `puppyone-agent-session` stream to the Window process's local Unix socket.
///
/// - If the Window is listening and accepts the handshake, relays raw Channel 1
///   bytes bidirectionally until EOF or immediate disconnect on consent revocation.
/// - If no Window is listening, answers Channel 1 requests with
///   [`SessionPortError::app_not_running`] (`app_not_running`).
pub async fn forward_ssh_channel<S>(
    mut ssh_stream: S,
    bridge_dir: PathBuf,
    folder_id: String,
    grant_root: PathBuf,
    capabilities: Vec<Capability>,
    allow: Allow,
    mut stop: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    if !allow(Capability::Agent) || *stop.borrow() || is_home_directory(&grant_root) {
        let _ = ssh_stream.shutdown().await;
        return;
    }
    let (bridge_stream, rest) =
        match connect_bridge(&bridge_dir, &folder_id, &grant_root, &capabilities).await {
            Ok(connected) => connected,
            Err(BridgeConnectError::AppNotRunning) => {
                serve_error_channel(ssh_stream, allow, stop, SessionPortError::app_not_running())
                    .await;
                return;
            }
            Err(BridgeConnectError::PermissionDenied) => {
                serve_error_channel(
                    ssh_stream,
                    allow,
                    stop,
                    SessionPortError::permission_denied(
                        "folder.agent capability is revoked or unavailable.",
                    ),
                )
                .await;
                return;
            }
        };

    let mut prefixed_bridge = PrefixedStream::new(rest, bridge_stream);
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut ssh_stream, &mut prefixed_bridge) => {}
        _ = wait_shutdown(&mut stop) => {}
        _ = wait_revoked(&allow) => {}
    }
    let _ = ssh_stream.shutdown().await;
    let _ = prefixed_bridge.shutdown().await;
}

/// Helper for tests/diagnostics verifying the JSON welcome envelope shape.
#[allow(dead_code)]
fn _welcome_value() -> Value {
    json!({"type": "welcome"})
}
