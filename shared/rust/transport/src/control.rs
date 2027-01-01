//! The local control channel between the App and the Server (`control.mjs`):
//! one JSON object per line over a Unix socket in the Server's own state
//! directory. Only this user can reach it: the directory and socket are
//! 0700/0600, and every connection first presents the token the Server wrote
//! there (0600). Both ends can call the other: the App asks the Server to
//! share or stop, and the Server asks the App for the few Cloud calls that
//! need the signed-in person.
use crate::platform::local_ipc;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
};

const MAX_LINE: usize = 1024 * 1024;
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// Bump on incompatible control or local engine changes, independent of app releases.
pub const SERVER_PROTOCOL: u64 = 1;

/// `hostControlPaths`: a long state directory gets a short socket in a
/// private directory of this user's home instead (104 bytes on macOS).
pub fn paths(dir: &Path) -> (PathBuf, PathBuf) {
    (local_ipc::endpoint_path(dir), dir.join("control-token"))
}

pub type Handler =
    Arc<dyn Fn(String, Value) -> BoxFuture<'static, Result<Value, String>> + Send + Sync>;
pub type Events = Arc<dyn Fn(String, Value) + Send + Sync>;

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;
/// One end of the channel: it calls the other and answers its calls.
#[derive(Clone)]
pub struct Peer {
    send: mpsc::UnboundedSender<String>,
    pending: Pending,
    closed: Arc<AtomicBool>,
}
impl Peer {
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        if self.is_closed() {
            return Err("PuppyOne Server disconnected.".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (reply, answer) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), reply);
        let line = json!({"type": "call", "id": id, "method": method, "params": params});
        let _ = self.send.send(line.to_string());
        match tokio::time::timeout(CALL_TIMEOUT, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("PuppyOne Server disconnected.".into()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err("PuppyOne Server did not answer.".into())
            }
        }
    }
    pub fn emit(&self, event: &str, data: Value) {
        let _ = self
            .send
            .send(json!({"type": "event", "event": event, "data": data}).to_string());
    }
}

/// Runs the RPC over `stream` after the hello; `rest` is what followed it.
pub fn run_peer<S>(
    stream: S,
    rest: Vec<u8>,
    handler: Handler,
    events: Events,
    on_close: impl FnOnce() + Send + 'static,
) -> Peer
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let (send, mut lines) = mpsc::unbounded_channel::<String>();
    let peer = Peer {
        send,
        pending: Arc::default(),
        closed: Arc::default(),
    };
    let (reader_done, mut finish) = oneshot::channel();
    tokio::spawn(async move {
        while let Some(mut line) = tokio::select! {
            _ = &mut finish => None,
            line = lines.recv() => line,
        } {
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        let _ = write.shutdown().await;
    });
    // Keeping a full Peer in the reader leaks every abandoned probe and
    // failed configuration until the whole app exits.
    let replies = peer.send.downgrade();
    let closed = peer.closed.clone();
    let pending = peer.pending.clone();
    tokio::spawn(async move {
        let mut input = BufReader::new(tokio::io::AsyncReadExt::chain(
            std::io::Cursor::new(rest),
            read,
        ));
        loop {
            let mut line = Vec::new();
            match input.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) if line.len() > MAX_LINE => break,
                Ok(_) => {}
            }
            let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                break;
            };
            match message["type"].as_str() {
                Some("event") => events(
                    message["event"].as_str().unwrap_or_default().to_owned(),
                    message["data"].clone(),
                ),
                Some("result") | Some("error") => {
                    let id = message["id"].as_str().unwrap_or_default();
                    if let Some(waiter) = pending.lock().unwrap().remove(id) {
                        let _ = waiter.send(if message["type"] == "result" {
                            Ok(message["result"].clone())
                        } else {
                            Err(message["message"]
                                .as_str()
                                .unwrap_or("PuppyOne Server call failed.")
                                .to_owned())
                        });
                    }
                }
                Some("call") => {
                    let Some(send) = replies.upgrade() else { break };
                    let handler = handler.clone();
                    let id = message["id"].clone();
                    let method = message["method"].as_str().unwrap_or_default().to_owned();
                    let params = message["params"].clone();
                    tokio::spawn(async move {
                        let reply = match handler(method, params).await {
                            Ok(result) => json!({"type": "result", "id": id, "result": result}),
                            Err(message) => json!({"type": "error", "id": id, "message": message}),
                        };
                        let _ = send.send(reply.to_string());
                    });
                }
                _ => {}
            }
        }
        closed.store(true, Ordering::SeqCst);
        let _ = reader_done.send(());
        for (_, waiter) in pending.lock().unwrap().drain() {
            let _ = waiter.send(Err("PuppyOne Server disconnected.".into()));
        }
        on_close();
    });
    peer
}

async fn connect_raw(socket: &Path) -> std::io::Result<local_ipc::Stream> {
    local_ipc::connect(socket).await
}

/// Connects as the App (or another local client); fails when no Server listens.
pub async fn connect(
    dir: &Path,
    role: &str,
    handler: Handler,
    events: Events,
    on_close: impl FnOnce() + Send + 'static,
) -> Result<Peer, String> {
    let (socket, token_file) = paths(dir);
    let token = std::fs::read_to_string(&token_file).map_err(|e| e.to_string())?;
    let mut stream = connect_raw(&socket).await.map_err(|e| e.to_string())?;
    let hello = json!({"type": "hello", "token": token.trim(), "role": role});
    stream
        .write_all(format!("{hello}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(&mut stream);
    let mut welcome = Vec::new();
    tokio::time::timeout(HELLO_TIMEOUT, reader.read_until(b'\n', &mut welcome))
        .await
        .map_err(|_| "PuppyOne Server did not answer.".to_owned())?
        .map_err(|e| e.to_string())?;
    let rest = reader.buffer().to_vec();
    drop(reader);
    let welcome: Value = serde_json::from_slice(&welcome).unwrap_or_default();
    if welcome["type"] != "welcome" {
        return Err("PuppyOne Server refused this client.".into());
    }
    Ok(run_peer(stream, rest, handler, events, on_close))
}

use serde::{Deserialize, Serialize};

/// Who is signed in on the App, never a credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonSession {
    pub user_id: String,
    pub session_generation: String,
    pub api_base_url: String,
    /// Whether the person lets PuppyOne compute bill them (the App's
    /// Payments setting); an App that does not say has it off.
    #[serde(default)]
    pub payments: bool,
}

/// `process.platform`, as the Cloud names it.
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        _ => "linux",
    }
}
/// Only device registration and its resources can be delegated
/// to the signed-in Client. Match full path segments at both ends of IPC.
pub fn is_registration_route(route: &str) -> bool {
    if route == "/hosts/devices" {
        return true;
    }
    let Some(rest) = route.strip_prefix("/hosts/devices/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let id = |s: &str| s.len() == 36 && uuid::Uuid::try_parse(s).is_ok();
    match parts.as_slice() {
        [device] => id(device),
        [device, "folders" | "attachments"] => id(device),
        [device, "folders", folder] => id(device) && id(folder),
        _ => false,
    }
}
