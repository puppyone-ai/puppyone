//! Pluggable remote [`ProcessIo`] / [`Spawner`] transport backed by the
//! Personal Agent VM's thin resident `execd` daemon over NDJSON WebSocket
//! streams (`10-personal-byo-agent-control-plane.md`).
//!
//! Because all native Rust protocol adapters (`CodexAppServerAdapter`,
//! `ClaudeAgentSdkAdapter`, `PiRpcAdapter`, ACP adapters) operate strictly on
//! [`ProcessIo`] (`stdin`/`stdout`/`stderr`/`exit`/`kill`), swapping local
//! `spawn_managed_process` for [`remote_process_spawner`] lets the exact same
//! non-GUI `po-agent` adapters drive CLIs inside a remote sandbox VM with live
//! streaming, structured tool events, cancellation, and transparent
//! `proc.attach { from_seq }` reconnect resume after transient drops.

use super::jsonl_rpc_connection::{ConnectionOptions, ProcessIo, Spawner};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::cloud::auth::{ScreenReceiver, ScreenSender, ScreenSocket};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::future::LocalBoxFuture;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tokio::task::spawn_local;

/// Remote workspace root inside the Personal Agent VM.
pub const REMOTE_WORKSPACE_ROOT: &str = "/workspace/repo";

/// Environment override keys allowed by `execd` (`daemon.mjs:SAFE_ENV_KEYS`).
const SAFE_REMOTE_ENV_KEYS: &[&str] = &[
    "CI",
    "NO_COLOR",
    "FORCE_COLOR",
    "TERM",
    "LANG",
    "LC_ALL",
    "TZ",
    "DEBUG",
    "RUST_LOG",
    "OPENAI_LOG",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
];

/// Async future returned by [`RemoteExecTransport`] and [`RemoteExecConnector`].
pub type RemoteExecFuture<T> = LocalBoxFuture<'static, AgentResult<T>>;

/// Bidirectional NDJSON text frame transport to one remote `execd` session.
pub trait RemoteExecTransport {
    fn send_text(&self, text: String) -> RemoteExecFuture<()>;
    fn recv_text(&self) -> RemoteExecFuture<Option<String>>;
    fn close(&self) -> RemoteExecFuture<()>;
}

/// Opens a fresh `execd` transport stream (for initial `proc.spawn` and for
/// transparent `proc.attach { from_seq }` reconnects after network drops).
pub type RemoteExecConnector = Rc<dyn Fn() -> RemoteExecFuture<Rc<dyn RemoteExecTransport>>>;

/// Production [`RemoteExecTransport`] backed by a [`ScreenSocket`] opened via
/// `Broker::agent_exec_stream` (`Sec-WebSocket-Protocol: puppyone.agent-exec.v1`).
pub struct ScreenSocketExecTransport {
    sender: ScreenSender,
    receiver: Rc<ScreenReceiver>,
}

impl ScreenSocketExecTransport {
    pub fn new(socket: ScreenSocket) -> Self {
        let (sender, receiver) = socket.into_split();
        Self {
            sender,
            receiver: Rc::new(receiver),
        }
    }
}

impl RemoteExecTransport for ScreenSocketExecTransport {
    fn send_text(&self, text: String) -> RemoteExecFuture<()> {
        let sender = self.sender.clone();
        Box::pin(async move {
            sender
                .send(text.into_bytes())
                .await
                .map_err(|_| AgentError::new("Remote exec WebSocket send failed."))
        })
    }

    fn recv_text(&self) -> RemoteExecFuture<Option<String>> {
        let receiver = self.receiver.clone();
        Box::pin(async move {
            match receiver.recv().await {
                Some(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
                None => Ok(None),
            }
        })
    }

    fn close(&self) -> RemoteExecFuture<()> {
        let sender = self.sender.clone();
        let receiver = self.receiver.clone();
        Box::pin(async move {
            sender.close();
            receiver.close();
            Ok(())
        })
    }
}

/// Spawn & reconnect tuning for [`remote_process_spawner`].
#[derive(Clone, Debug)]
pub struct RemoteProcessConfig {
    /// Explicit relative `cwd` inside `/workspace/repo` (`None` uses normalized `options.cwd`).
    pub cwd: Option<String>,
    /// `"workspace"` (default) or `"home"`.
    pub cwd_mode: Option<String>,
    /// Optional supersede group key passed to `execd` `proc.spawn`.
    pub group_key: Option<String>,
    /// Optional server-side process TTL in milliseconds.
    pub ttl_ms: Option<u64>,
    /// Maximum number of `proc.attach { from_seq }` reconnect attempts on drop.
    pub max_reconnect_attempts: usize,
    /// Base delay in milliseconds for exponential reconnect backoff.
    pub reconnect_base_delay_ms: u64,
}

impl Default for RemoteProcessConfig {
    fn default() -> Self {
        Self {
            cwd: None,
            cwd_mode: None,
            group_key: None,
            ttl_ms: None,
            max_reconnect_attempts: 5,
            reconnect_base_delay_ms: 150,
        }
    }
}

/// Extracts the bare CLI binary name (`codex`, `claude`, `opencode`, `pi`, …)
/// from a local or synthetic executable path so the Control Plane allowlist and
/// `execd`'s `BINARY_NAME_RE` never see host paths or directory traversal.
pub fn normalize_remote_binary(executable_path: &Path) -> AgentResult<String> {
    let raw = executable_path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            AgentError::new(format!(
                "Invalid remote executable path: {}",
                executable_path.display()
            ))
        })?;
    if raw == "."
        || raw == ".."
        || raw.len() > 64
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
    {
        return Err(AgentError::new(format!(
            "Disallowed remote binary name: {raw}"
        )));
    }
    Ok(raw.to_owned())
}

/// Normalizes a requested working directory to a safe relative path under
/// `/workspace/repo`, returning `None` when the default workspace root applies.
pub fn normalize_remote_cwd(explicit_cwd: Option<&str>, options_cwd: &Path) -> Option<String> {
    if let Some(cwd) = explicit_cwd.map(str::trim).filter(|c| !c.is_empty()) {
        return Some(cwd.to_owned());
    }
    let raw = options_cwd.to_str()?.trim();
    if raw.is_empty() || raw == REMOTE_WORKSPACE_ROOT {
        return None;
    }
    raw.strip_prefix(&format!("{REMOTE_WORKSPACE_ROOT}/"))
        .map(str::trim)
        .filter(|rel| !rel.is_empty() && !rel.split('/').any(|seg| seg == ".."))
        .map(str::to_owned)
}

/// Filters `ConnectionOptions.env` down to the safe allowlisted override keys
/// accepted by `execd`, preventing host `HOME`/`PATH`/secret leakage.
pub fn filter_safe_remote_env(env: Option<&[(String, String)]>) -> Option<Map<String, Value>> {
    let entries = env?;
    let mut out = Map::new();
    for (key, value) in entries {
        if SAFE_REMOTE_ENV_KEYS.contains(&key.as_str())
            && !value.contains('\0')
            && value.len() <= 2048
        {
            out.insert(key.clone(), Value::String(value.clone()));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Returns a standard [`Spawner`] that launches and streams processes inside
/// the caller's Personal Agent VM via `execd` NDJSON framing.
pub fn remote_process_spawner(
    connector: RemoteExecConnector,
    config: RemoteProcessConfig,
) -> Spawner {
    Rc::new(
        move |options: &ConnectionOptions| -> AgentResult<ProcessIo> {
            let binary = normalize_remote_binary(&options.executable_path)?;
            let args = options.args.clone();
            let cwd = normalize_remote_cwd(config.cwd.as_deref(), &options.cwd);
            let env_overrides = filter_safe_remote_env(options.env.as_deref());
            let proc_id = format!("p-{}", uuid::Uuid::new_v4().simple());

            let (client_stdin, worker_stdin) = tokio::io::duplex(256 << 10);
            let (worker_stdout, client_stdout) = tokio::io::duplex(1 << 20);
            let (worker_stderr, client_stderr) = tokio::io::duplex(256 << 10);
            let (exit_tx, exit_rx) =
                oneshot::channel::<(Option<i32>, Option<String>, Option<AgentError>)>();
            let (kill_tx, kill_rx) = mpsc::unbounded_channel::<bool>();

            let connector = connector.clone();
            let config = config.clone();
            spawn_local(async move {
                let outcome = run_remote_process_loop(
                    connector,
                    config,
                    RemoteSpawnSpec {
                        proc_id,
                        binary,
                        args,
                        cwd,
                        env_overrides,
                    },
                    worker_stdin,
                    worker_stdout,
                    worker_stderr,
                    kill_rx,
                )
                .await;
                let _ = exit_tx.send(outcome);
            });

            Ok(ProcessIo {
                stdin: Box::new(client_stdin),
                stdout: Box::new(client_stdout),
                stderr: Box::new(client_stderr),
                exit: Box::pin(async move {
                    match exit_rx.await {
                        Ok(outcome) => outcome,
                        Err(_) => (None, Some("SIGKILL".into()), None),
                    }
                }),
                kill: Rc::new(move |force| kill_tx.send(force).is_ok()),
            })
        },
    )
}

struct RemoteSpawnSpec {
    proc_id: String,
    binary: String,
    args: Vec<String>,
    cwd: Option<String>,
    env_overrides: Option<Map<String, Value>>,
}

enum FrameAction {
    Continue,
    Exited(Option<i32>, Option<String>),
    Fatal(AgentError),
}

fn decode_chunk(frame: &Value) -> Vec<u8> {
    let data = frame
        .get("data")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if frame.get("encoding").and_then(Value::as_str) == Some("base64") {
        BASE64
            .decode(data.as_bytes())
            .unwrap_or_else(|_| data.as_bytes().to_vec())
    } else {
        data.as_bytes().to_vec()
    }
}

async fn apply_process_frame(
    frame: &Value,
    proc_id: &str,
    last_seq: &mut u64,
    worker_stdout: &mut tokio::io::DuplexStream,
    worker_stderr: &mut tokio::io::DuplexStream,
) -> FrameAction {
    let frame_type = frame
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if let Some(frame_proc) = frame.get("proc_id").and_then(Value::as_str)
        && frame_proc != proc_id
    {
        return FrameAction::Continue;
    }
    if let Some(seq) = frame.get("seq").and_then(Value::as_u64) {
        if seq <= *last_seq {
            return FrameAction::Continue;
        }
        *last_seq = seq;
    }

    match frame_type {
        "proc.stdout" => {
            let bytes = decode_chunk(frame);
            if !bytes.is_empty() {
                let _ = worker_stdout.write_all(&bytes).await;
                let _ = worker_stdout.flush().await;
            }
            FrameAction::Continue
        }
        "proc.stderr" => {
            let bytes = decode_chunk(frame);
            if !bytes.is_empty() {
                let _ = worker_stderr.write_all(&bytes).await;
                let _ = worker_stderr.flush().await;
            }
            FrameAction::Continue
        }
        "proc.exit" => {
            let code = frame
                .get("code")
                .and_then(Value::as_i64)
                .and_then(|c| i32::try_from(c).ok());
            let signal = frame
                .get("signal")
                .and_then(Value::as_str)
                .map(str::to_owned);
            FrameAction::Exited(code, signal)
        }
        "error" => {
            let code = frame
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("exec_error");
            let msg = frame
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Remote execd returned an error.");
            let line = format!("[execd:{code}] {msg}\n");
            let _ = worker_stderr.write_all(line.as_bytes()).await;
            let _ = worker_stderr.flush().await;
            if matches!(
                code,
                "proc_not_found"
                    | "binary_not_allowed"
                    | "spawn_rejected"
                    | "spawn_failed"
                    | "unsupported_operation"
            ) {
                FrameAction::Fatal(AgentError::new(format!("{code}: {msg}")))
            } else {
                FrameAction::Continue
            }
        }
        _ => FrameAction::Continue,
    }
}

async fn finish_streams(
    mut worker_stdout: tokio::io::DuplexStream,
    mut worker_stderr: tokio::io::DuplexStream,
    transport: Option<Rc<dyn RemoteExecTransport>>,
) {
    let _ = worker_stdout.flush().await;
    let _ = worker_stdout.shutdown().await;
    let _ = worker_stderr.flush().await;
    let _ = worker_stderr.shutdown().await;
    drop(worker_stdout);
    drop(worker_stderr);
    // Allow readers (e.g. JsonlRpcConnection) to drain final stdout/stderr lines
    // before the `exit` future resolves.
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    if let Some(t) = transport {
        let _ = t.close().await;
    }
}

async fn run_remote_process_loop(
    connector: RemoteExecConnector,
    config: RemoteProcessConfig,
    spec: RemoteSpawnSpec,
    mut worker_stdin: tokio::io::DuplexStream,
    mut worker_stdout: tokio::io::DuplexStream,
    mut worker_stderr: tokio::io::DuplexStream,
    mut kill_rx: mpsc::UnboundedReceiver<bool>,
) -> (Option<i32>, Option<String>, Option<AgentError>) {
    let mut transport = match connector().await {
        Ok(t) => t,
        Err(err) => {
            let msg = format!("Failed to connect to remote execd: {}\n", err.message);
            let _ = worker_stderr.write_all(msg.as_bytes()).await;
            finish_streams(worker_stdout, worker_stderr, None).await;
            return (Some(1), None, Some(err));
        }
    };

    let spawn_req_id = format!("spawn-{}", uuid::Uuid::new_v4().simple());
    let mut spawn_payload = json!({
        "type": "proc.spawn",
        "req_id": spawn_req_id,
        "proc_id": spec.proc_id,
        "binary": spec.binary,
        "args": spec.args,
    });
    if let Some(obj) = spawn_payload.as_object_mut() {
        if let Some(cwd) = &spec.cwd {
            obj.insert("cwd".into(), Value::String(cwd.clone()));
        }
        if let Some(mode) = &config.cwd_mode {
            obj.insert("cwd_mode".into(), Value::String(mode.clone()));
        }
        if let Some(env) = &spec.env_overrides {
            obj.insert("env_overrides".into(), Value::Object(env.clone()));
        }
        if let Some(group) = &config.group_key {
            obj.insert("group_key".into(), Value::String(group.clone()));
        }
        if let Some(ttl) = config.ttl_ms {
            obj.insert("ttl_ms".into(), json!(ttl));
        }
    }

    if let Err(err) = transport.send_text(spawn_payload.to_string()).await {
        let msg = format!("Failed to send proc.spawn: {}\n", err.message);
        let _ = worker_stderr.write_all(msg.as_bytes()).await;
        finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
        return (Some(1), None, Some(err));
    }

    // Wait for `proc.spawned` acknowledgement (or startup error).
    let mut last_seq: u64 = 0;
    let mut spawned = false;
    while !spawned {
        match transport.recv_text().await {
            Ok(Some(text)) => {
                for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let Ok(frame) = serde_json::from_str::<Value>(line) else {
                        continue;
                    };
                    match frame.get("type").and_then(Value::as_str) {
                        Some("proc.spawned")
                            if frame.get("proc_id").and_then(Value::as_str)
                                == Some(spec.proc_id.as_str()) =>
                        {
                            spawned = true;
                        }
                        Some("error")
                            if frame.get("req_id").and_then(Value::as_str)
                                == Some(spawn_req_id.as_str()) =>
                        {
                            let code = frame
                                .get("code")
                                .and_then(Value::as_str)
                                .unwrap_or("spawn_failed");
                            let msg = frame
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("Remote spawn rejected.");
                            let err = AgentError::new(format!("{code}: {msg}"));
                            let line = format!("[execd:{code}] {msg}\n");
                            let _ = worker_stderr.write_all(line.as_bytes()).await;
                            finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                            return (Some(1), None, Some(err));
                        }
                        _ => {
                            match apply_process_frame(
                                &frame,
                                &spec.proc_id,
                                &mut last_seq,
                                &mut worker_stdout,
                                &mut worker_stderr,
                            )
                            .await
                            {
                                FrameAction::Continue => {}
                                FrameAction::Exited(code, signal) => {
                                    finish_streams(worker_stdout, worker_stderr, Some(transport))
                                        .await;
                                    return (code, signal, None);
                                }
                                FrameAction::Fatal(err) => {
                                    finish_streams(worker_stdout, worker_stderr, Some(transport))
                                        .await;
                                    return (Some(1), None, Some(err));
                                }
                            }
                        }
                    }
                }
            }
            Ok(None) => {
                let err = AgentError::new("Remote execd disconnected before proc.spawned.");
                let _ = worker_stderr
                    .write_all(format!("{}\n", err.message).as_bytes())
                    .await;
                finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                return (Some(1), None, Some(err));
            }
            Err(err) => {
                let _ = worker_stderr
                    .write_all(format!("{}\n", err.message).as_bytes())
                    .await;
                finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                return (Some(1), None, Some(err));
            }
        }
    }

    let mut stdin_buf = vec![0u8; 32 * 1024];
    let mut stdin_eof = false;
    let mut pending_kill: Option<bool> = None;

    loop {
        let mut disconnect_reason: Option<String> = None;

        tokio::select! {
            read_res = worker_stdin.read(&mut stdin_buf), if !stdin_eof => {
                match read_res {
                    Ok(0) => {
                        stdin_eof = true;
                        let frame = json!({
                            "type": "proc.stdin",
                            "proc_id": spec.proc_id,
                            "eof": true,
                        });
                        if let Err(err) = transport.send_text(frame.to_string()).await {
                            disconnect_reason = Some(err.message);
                        }
                    }
                    Ok(n) => {
                        let frame = json!({
                            "type": "proc.stdin",
                            "proc_id": spec.proc_id,
                            "encoding": "base64",
                            "data": BASE64.encode(&stdin_buf[..n]),
                        });
                        if let Err(err) = transport.send_text(frame.to_string()).await {
                            disconnect_reason = Some(err.message);
                        }
                    }
                    Err(_) => {
                        stdin_eof = true;
                    }
                }
            }
            Some(force) = kill_rx.recv() => {
                pending_kill = Some(pending_kill.unwrap_or(false) || force);
                let frame = json!({
                    "type": "proc.stop",
                    "proc_id": spec.proc_id,
                    "force": force,
                });
                if let Err(err) = transport.send_text(frame.to_string()).await {
                    disconnect_reason = Some(err.message);
                } else {
                    pending_kill = None;
                }
            }
            recv_res = transport.recv_text() => {
                match recv_res {
                    Ok(Some(text)) => {
                        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                            let Ok(frame) = serde_json::from_str::<Value>(line) else {
                                continue;
                            };
                            match apply_process_frame(
                                &frame,
                                &spec.proc_id,
                                &mut last_seq,
                                &mut worker_stdout,
                                &mut worker_stderr,
                            ).await {
                                FrameAction::Continue => {}
                                FrameAction::Exited(code, signal) => {
                                    finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                                    return (code, signal, None);
                                }
                                FrameAction::Fatal(err) => {
                                    finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                                    return (Some(1), None, Some(err));
                                }
                            }
                        }
                    }
                    Ok(None) => {
                        disconnect_reason = Some("Remote execd stream closed unexpectedly.".into());
                    }
                    Err(err) => {
                        disconnect_reason = Some(err.message);
                    }
                }
            }
        }

        if let Some(reason) = disconnect_reason {
            let _ = transport.close().await;
            let mut reattached = false;
            let mut last_err = AgentError::new(reason);

            for attempt in 0..config.max_reconnect_attempts {
                while let Ok(force) = kill_rx.try_recv() {
                    pending_kill = Some(pending_kill.unwrap_or(false) || force);
                }
                let shift = u32::try_from(attempt).unwrap_or(4).min(4);
                let delay_ms = config
                    .reconnect_base_delay_ms
                    .saturating_mul(1u64 << shift)
                    .min(2_000);
                if delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }

                let next_transport = match connector().await {
                    Ok(t) => t,
                    Err(err) => {
                        last_err = err;
                        continue;
                    }
                };
                let attach_req_id = format!("attach-{}", uuid::Uuid::new_v4().simple());
                let attach = json!({
                    "type": "proc.attach",
                    "req_id": attach_req_id,
                    "proc_id": spec.proc_id,
                    "from_seq": last_seq.saturating_add(1),
                });
                if let Err(err) = next_transport.send_text(attach.to_string()).await {
                    let _ = next_transport.close().await;
                    last_err = err;
                    continue;
                }

                // Wait for `proc.attached` ack (processing any early frames safely).
                let mut acked = false;
                let mut fatal_attach = None;
                let mut attached_alive = true;
                let mut attached_latest_seq = last_seq;
                while !acked {
                    match next_transport.recv_text().await {
                        Ok(Some(text)) => {
                            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                                let Ok(frame) = serde_json::from_str::<Value>(line) else {
                                    continue;
                                };
                                match frame.get("type").and_then(Value::as_str) {
                                    Some("proc.attached")
                                        if frame.get("proc_id").and_then(Value::as_str)
                                            == Some(spec.proc_id.as_str()) =>
                                    {
                                        acked = true;
                                        attached_alive = frame
                                            .get("alive")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(true);
                                        attached_latest_seq = frame
                                            .get("latest_seq")
                                            .and_then(Value::as_u64)
                                            .unwrap_or(last_seq);
                                    }
                                    Some("error")
                                        if frame.get("req_id").and_then(Value::as_str)
                                            == Some(attach_req_id.as_str()) =>
                                    {
                                        let code = frame
                                            .get("code")
                                            .and_then(Value::as_str)
                                            .unwrap_or("attach_failed");
                                        let msg = frame
                                            .get("message")
                                            .and_then(Value::as_str)
                                            .unwrap_or("Failed to reattach to remote process.");
                                        fatal_attach =
                                            Some(AgentError::new(format!("{code}: {msg}")));
                                        break;
                                    }
                                    _ => {
                                        match apply_process_frame(
                                            &frame,
                                            &spec.proc_id,
                                            &mut last_seq,
                                            &mut worker_stdout,
                                            &mut worker_stderr,
                                        )
                                        .await
                                        {
                                            FrameAction::Continue => {}
                                            FrameAction::Exited(code, signal) => {
                                                finish_streams(
                                                    worker_stdout,
                                                    worker_stderr,
                                                    Some(next_transport),
                                                )
                                                .await;
                                                return (code, signal, None);
                                            }
                                            FrameAction::Fatal(err) => {
                                                finish_streams(
                                                    worker_stdout,
                                                    worker_stderr,
                                                    Some(next_transport),
                                                )
                                                .await;
                                                return (Some(1), None, Some(err));
                                            }
                                        }
                                    }
                                }
                            }
                            if fatal_attach.is_some() {
                                break;
                            }
                        }
                        Ok(None) => {
                            last_err = AgentError::new(
                                "Remote execd closed during proc.attach handshake.",
                            );
                            break;
                        }
                        Err(err) => {
                            last_err = err;
                            break;
                        }
                    }
                }

                if let Some(err) = fatal_attach {
                    let _ = worker_stderr
                        .write_all(format!("{}\n", err.message).as_bytes())
                        .await;
                    finish_streams(worker_stdout, worker_stderr, Some(next_transport)).await;
                    return (Some(1), None, Some(err));
                }

                if acked {
                    transport = next_transport;
                    if let Some(force) = pending_kill.take() {
                        let stop = json!({
                            "type": "proc.stop",
                            "proc_id": spec.proc_id,
                            "force": force,
                        });
                        let _ = transport.send_text(stop.to_string()).await;
                    }
                    // If the process already exited and no buffered events remain
                    // past `last_seq`, finish cleanly instead of hanging forever.
                    if !attached_alive && attached_latest_seq <= last_seq {
                        finish_streams(worker_stdout, worker_stderr, Some(transport)).await;
                        return (Some(0), None, None);
                    }
                    reattached = true;
                    break;
                }
                let _ = next_transport.close().await;
            }

            if !reattached {
                let _ = worker_stderr
                    .write_all(format!("{}\n", last_err.message).as_bytes())
                    .await;
                finish_streams(worker_stdout, worker_stderr, None).await;
                return (None, None, Some(last_err));
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::transports::jsonl_rpc_connection::{
        ConnectionEvent, JsonlRpcConnection, RequestOptions,
    };
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use tokio::task::LocalSet;

    #[derive(Clone)]
    struct InMemoryTransport {
        out_tx: mpsc::UnboundedSender<String>,
        in_rx: Rc<RefCell<mpsc::UnboundedReceiver<Option<String>>>>,
        closed: Rc<Cell<bool>>,
    }

    impl InMemoryTransport {
        fn pair() -> (
            Rc<Self>,
            mpsc::UnboundedReceiver<String>,
            mpsc::UnboundedSender<Option<String>>,
        ) {
            let (out_tx, out_rx) = mpsc::unbounded_channel();
            let (in_tx, in_rx) = mpsc::unbounded_channel();
            let transport = Rc::new(Self {
                out_tx,
                in_rx: Rc::new(RefCell::new(in_rx)),
                closed: Rc::new(Cell::new(false)),
            });
            (transport, out_rx, in_tx)
        }
    }

    impl RemoteExecTransport for InMemoryTransport {
        fn send_text(&self, text: String) -> RemoteExecFuture<()> {
            let closed = self.closed.get();
            let tx = self.out_tx.clone();
            Box::pin(async move {
                if closed {
                    return Err(AgentError::new("transport closed"));
                }
                tx.send(text)
                    .map_err(|_| AgentError::new("transport receiver dropped"))
            })
        }

        // A single-threaded test fake: one reader awaits its queue at a time.
        #[allow(clippy::await_holding_refcell_ref)]
        fn recv_text(&self) -> RemoteExecFuture<Option<String>> {
            let rx = self.in_rx.clone();
            Box::pin(async move {
                let mut guard = rx.borrow_mut();
                match guard.recv().await {
                    Some(item) => Ok(item),
                    None => Ok(None),
                }
            })
        }

        fn close(&self) -> RemoteExecFuture<()> {
            self.closed.set(true);
            Box::pin(async { Ok(()) })
        }
    }

    #[test]
    fn normalizes_binary_cwd_and_filters_unsafe_env_keys() {
        assert_eq!(
            normalize_remote_binary(Path::new("/opt/puppyone/agents/bin/codex")).unwrap(),
            "codex"
        );
        assert_eq!(
            normalize_remote_binary(Path::new("claude")).unwrap(),
            "claude"
        );
        assert!(normalize_remote_binary(Path::new("..")).is_err());
        assert!(normalize_remote_binary(Path::new("bad;sh")).is_err());

        assert_eq!(
            normalize_remote_cwd(None, Path::new("/workspace/repo")),
            None
        );
        assert_eq!(
            normalize_remote_cwd(None, Path::new("/workspace/repo/apps/web")),
            Some("apps/web".into())
        );
        assert_eq!(
            normalize_remote_cwd(None, Path::new("/Users/alice/local-host-dir")),
            None
        );
        assert_eq!(
            normalize_remote_cwd(Some("packages/core"), Path::new("/workspace/repo")),
            Some("packages/core".into())
        );

        let filtered = filter_safe_remote_env(Some(&[
            ("HOME".into(), "/Users/alice".into()),
            ("PATH".into(), "/opt/homebrew/bin".into()),
            ("NODE_OPTIONS".into(), "--require=/tmp/evil.js".into()),
            ("NO_COLOR".into(), "1".into()),
            ("TERM".into(), "xterm-256color".into()),
        ]))
        .unwrap();
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered.get("NO_COLOR").and_then(Value::as_str), Some("1"));
        assert_eq!(
            filtered.get("TERM").and_then(Value::as_str),
            Some("xterm-256color")
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn jsonl_rpc_connection_runs_round_trip_and_stop_over_remote_process_spawner() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (transport, mut from_client, to_client) = InMemoryTransport::pair();
                let connector: RemoteExecConnector = {
                    let transport = transport.clone();
                    Rc::new(move || {
                        let t = transport.clone() as Rc<dyn RemoteExecTransport>;
                        Box::pin(async move { Ok(t) })
                    })
                };

                let spawn_seen = Rc::new(RefCell::new(None::<Value>));
                let stop_seen = Rc::new(RefCell::new(None::<Value>));
                let spawn_seen_clone = spawn_seen.clone();
                let stop_seen_clone = stop_seen.clone();

                // Simulated remote `execd` hosting a JSON-RPC agent CLI.
                spawn_local(async move {
                    let mut seq = 0u64;
                    let mut proc_id = String::new();
                    while let Some(raw) = from_client.recv().await {
                        let msg: Value = serde_json::from_str(&raw).unwrap();
                        match msg["type"].as_str().unwrap() {
                            "proc.spawn" => {
                                *spawn_seen_clone.borrow_mut() = Some(msg.clone());
                                proc_id = msg["proc_id"].as_str().unwrap().to_owned();
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.spawned",
                                        "req_id": msg["req_id"],
                                        "proc_id": proc_id,
                                        "pid": 4242,
                                        "resolved_binary": "/opt/puppyone/agents/bin/codex",
                                    })
                                    .to_string(),
                                ));
                            }
                            "proc.stdin" => {
                                if msg.get("eof").and_then(Value::as_bool) == Some(true) {
                                    continue;
                                }
                                let raw_stdin = BASE64
                                    .decode(msg["data"].as_str().unwrap().as_bytes())
                                    .unwrap();
                                let rpc: Value =
                                    serde_json::from_slice(raw_stdin.trim_ascii()).unwrap();
                                if rpc["method"] == "initialize" {
                                    seq += 1;
                                    let reply = format!(
                                        "{}\n",
                                        json!({"id": rpc["id"], "result": {"server": "codex-remote"}})
                                    );
                                    let _ = to_client.send(Some(
                                        json!({
                                            "type": "proc.stdout",
                                            "proc_id": proc_id,
                                            "seq": seq,
                                            "encoding": "base64",
                                            "data": BASE64.encode(reply.as_bytes()),
                                        })
                                        .to_string(),
                                    ));
                                    seq += 1;
                                    let notif = format!(
                                        "{}\n",
                                        json!({"method": "agent/delta", "params": {"text": "你好远程沙盒"}})
                                    );
                                    let _ = to_client.send(Some(
                                        json!({
                                            "type": "proc.stdout",
                                            "proc_id": proc_id,
                                            "seq": seq,
                                            "encoding": "base64",
                                            "data": BASE64.encode(notif.as_bytes()),
                                        })
                                        .to_string(),
                                    ));
                                }
                            }
                            "proc.stop" => {
                                *stop_seen_clone.borrow_mut() = Some(msg.clone());
                                seq += 1;
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.exit",
                                        "proc_id": proc_id,
                                        "seq": seq,
                                        "code": 0,
                                        "signal": "SIGTERM",
                                    })
                                    .to_string(),
                                ));
                                break;
                            }
                            _ => {}
                        }
                    }
                });

                let spawner = remote_process_spawner(connector, RemoteProcessConfig::default());
                let conn = JsonlRpcConnection::spawn(ConnectionOptions {
                    executable_path: PathBuf::from("/opt/puppyone/agents/bin/codex"),
                    args: vec!["app-server".into(), "--listen".into(), "stdio://".into()],
                    cwd: PathBuf::from("/workspace/repo"),
                    env: Some(vec![
                        ("HOME".into(), "/Users/leak".into()),
                        ("NO_COLOR".into(), "1".into()),
                    ]),
                    spawner: Some(spawner),
                    ..Default::default()
                })
                .unwrap();

                let notifications = Rc::new(RefCell::new(Vec::<Value>::new()));
                let notif_clone = notifications.clone();
                conn.on(move |event| {
                    if let ConnectionEvent::Notification(v) = event {
                        notif_clone.borrow_mut().push(v);
                    }
                });

                let result = conn
                    .request("initialize", json!({"client": "test"}), RequestOptions::default())
                    .await
                    .unwrap();
                assert_eq!(result["server"], "codex-remote");

                // Allow notification delivery before disposal.
                tokio::time::sleep(Duration::from_millis(20)).await;
                assert_eq!(notifications.borrow().len(), 1);
                assert_eq!(notifications.borrow()[0]["params"]["text"], "你好远程沙盒");

                let spawn_frame = spawn_seen.borrow().clone().unwrap();
                assert_eq!(spawn_frame["binary"], "codex");
                assert_eq!(spawn_frame["args"], json!(["app-server", "--listen", "stdio://"]));
                assert!(spawn_frame.get("cwd").is_none());
                assert_eq!(spawn_frame["env_overrides"], json!({"NO_COLOR": "1"}));

                conn.dispose("done", true);
                let _ = conn.wait_for_exit(None).await.unwrap();
                let stop_frame = stop_seen.borrow().clone().unwrap();
                assert_eq!(stop_frame["type"], "proc.stop");
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn reconnects_with_proc_attach_from_seq_and_deduplicates_frames() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (t1, mut rx1, tx1) = InMemoryTransport::pair();
                let (t2, mut rx2, tx2) = InMemoryTransport::pair();
                let transports = Rc::new(RefCell::new(vec![
                    t1 as Rc<dyn RemoteExecTransport>,
                    t2 as Rc<dyn RemoteExecTransport>,
                ]));
                let connector: RemoteExecConnector = {
                    let transports = transports.clone();
                    Rc::new(move || {
                        let next = transports.borrow_mut().remove(0);
                        Box::pin(async move { Ok(next) })
                    })
                };

                let attach_seen = Rc::new(RefCell::new(None::<Value>));
                let attach_seen_clone = attach_seen.clone();

                spawn_local(async move {
                    // Connection 1: spawn -> emit seq 1 -> sudden disconnect!
                    let spawn_raw = rx1.recv().await.unwrap();
                    let spawn: Value = serde_json::from_str(&spawn_raw).unwrap();
                    let proc_id = spawn["proc_id"].as_str().unwrap().to_owned();
                    let _ = tx1.send(Some(
                        json!({
                            "type": "proc.spawned",
                            "req_id": spawn["req_id"],
                            "proc_id": proc_id,
                            "pid": 99,
                        })
                        .to_string(),
                    ));
                    let _ = tx1.send(Some(
                        json!({
                            "type": "proc.stdout",
                            "proc_id": proc_id,
                            "seq": 1,
                            "encoding": "base64",
                            "data": BASE64.encode(b"chunk-1\n"),
                        })
                        .to_string(),
                    ));
                    // Drop connection 1 abruptly before process exits!
                    let _ = tx1.send(None);
                    drop(tx1);

                    // Connection 2: expects `proc.attach { proc_id, from_seq: 2 }`.
                    let attach_raw = rx2.recv().await.unwrap();
                    let attach: Value = serde_json::from_str(&attach_raw).unwrap();
                    *attach_seen_clone.borrow_mut() = Some(attach.clone());
                    let _ = tx2.send(Some(
                        json!({
                            "type": "proc.attached",
                            "req_id": attach["req_id"],
                            "proc_id": proc_id,
                            "alive": false,
                            "latest_seq": 3,
                            "truncated": false,
                        })
                        .to_string(),
                    ));
                    // Send duplicate seq 1 (must be ignored!), then seq 2 + seq 3 exit.
                    let _ = tx2.send(Some(
                        json!({
                            "type": "proc.stdout",
                            "proc_id": proc_id,
                            "seq": 1,
                            "encoding": "base64",
                            "data": BASE64.encode(b"chunk-1\n"),
                        })
                        .to_string(),
                    ));
                    let _ = tx2.send(Some(
                        json!({
                            "type": "proc.stdout",
                            "proc_id": proc_id,
                            "seq": 2,
                            "encoding": "base64",
                            "data": BASE64.encode(b"chunk-2\n"),
                        })
                        .to_string(),
                    ));
                    let _ = tx2.send(Some(
                        json!({
                            "type": "proc.exit",
                            "proc_id": proc_id,
                            "seq": 3,
                            "code": 0,
                            "signal": null,
                        })
                        .to_string(),
                    ));
                });

                let spawner = remote_process_spawner(
                    connector,
                    RemoteProcessConfig {
                        max_reconnect_attempts: 3,
                        reconnect_base_delay_ms: 5,
                        ..Default::default()
                    },
                );
                let mut io = spawner(&ConnectionOptions {
                    executable_path: PathBuf::from("codex"),
                    args: vec!["--version".into()],
                    cwd: PathBuf::from("/workspace/repo"),
                    ..Default::default()
                })
                .unwrap();

                let mut collected = String::new();
                io.stdout.read_to_string(&mut collected).await.unwrap();
                let (code, signal, err) = io.exit.await;

                assert_eq!(collected, "chunk-1\nchunk-2\n");
                assert_eq!(code, Some(0));
                assert_eq!(signal, None);
                assert!(err.is_none());

                let attach = attach_seen.borrow().clone().unwrap();
                assert_eq!(attach["type"], "proc.attach");
                assert_eq!(attach["from_seq"], 2);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn surfaces_spawn_rejection_error_cleanly_on_stderr_and_exit() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (transport, mut from_client, to_client) = InMemoryTransport::pair();
                let connector: RemoteExecConnector = {
                    let transport = transport.clone();
                    Rc::new(move || {
                        let t = transport.clone() as Rc<dyn RemoteExecTransport>;
                        Box::pin(async move { Ok(t) })
                    })
                };

                spawn_local(async move {
                    let raw = from_client.recv().await.unwrap();
                    let spawn: Value = serde_json::from_str(&raw).unwrap();
                    let _ = to_client.send(Some(
                        json!({
                            "type": "error",
                            "req_id": spawn["req_id"],
                            "code": "binary_not_allowed",
                            "message": "Binary is not allowlisted",
                        })
                        .to_string(),
                    ));
                });

                let spawner = remote_process_spawner(connector, RemoteProcessConfig::default());
                let mut io = spawner(&ConnectionOptions {
                    executable_path: PathBuf::from("sh"),
                    args: vec![],
                    cwd: PathBuf::from("/workspace/repo"),
                    ..Default::default()
                })
                .unwrap();

                let mut err_text = String::new();
                io.stderr.read_to_string(&mut err_text).await.unwrap();
                let (code, _, err) = io.exit.await;

                assert_eq!(code, Some(1));
                assert!(err_text.contains("binary_not_allowed"));
                assert!(
                    err.as_ref()
                        .is_some_and(|e| e.message.contains("binary_not_allowed"))
                );
            })
            .await;
    }
}
