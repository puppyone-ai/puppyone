//! The local control channel between the App and the host (`control.mjs`):
//! one JSON object per line over a Unix socket in the host's own state
//! directory. Only this user can reach it: the directory and socket are
//! 0700/0600, and every connection first presents the token the host wrote
//! there (0600). Both ends can call the other: the App asks the host to
//! share or stop, and the host asks the App for the few Cloud calls that
//! need the signed-in person.
use super::service::{ServerService, Person, PersonSession};
use crate::platform::{fs as platform_fs, local_ipc};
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
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_CLIENTS: usize = 4;
/// Bump on incompatible control or local engine changes, independent of app releases.
pub const HOST_PROTOCOL: u64 = 1;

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
            return Err("Host service disconnected.".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (reply, answer) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), reply);
        let line = json!({"type": "call", "id": id, "method": method, "params": params});
        let _ = self.send.send(line.to_string());
        match tokio::time::timeout(CALL_TIMEOUT, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("Host service disconnected.".into()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err("Host service did not answer.".into())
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
fn run_peer<S>(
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
                                .unwrap_or("Host service call failed.")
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
            let _ = waiter.send(Err("Host service disconnected.".into()));
        }
        on_close();
    });
    peer
}

/// The App as the host's [`Person`]: its session and host routes.
struct AppPerson(Peer, Option<PersonSession>);
impl Person for AppPerson {
    fn session(&self) -> Option<PersonSession> {
        let value = block(self.0.call("session", json!({}))).ok()?;
        let current: PersonSession = serde_json::from_value(value).ok()?;
        if self.1.as_ref().is_some_and(|p| {
            p.user_id != current.user_id
                || p.api_base_url != current.api_base_url
                || p.session_generation != current.session_generation
        }) {
            return None;
        }
        Some(current)
    }
    fn api(&self, method: &str, route: &str, body: Option<Value>) -> Result<Value, String> {
        if !super::service::is_host_route(route) {
            return Err("This route is not available to the host service.".into());
        }
        block(self.0.call(
            "api",
            json!({"route": route, "expected": self.1, "init": {"method": method, "body": body}}),
        ))
    }
    fn verify_recovery(
        &self,
        expected: &PersonSession,
        device: Option<&str>,
    ) -> Result<bool, String> {
        let value = block(self.0.call(
            "verifyRegistration",
            json!({"expected": expected, "deviceId": device}),
        ))?;
        value
            .as_bool()
            .ok_or_else(|| "Invalid registration check.".to_owned())
    }
    fn register_device(&self, expected: &PersonSession, body: Value) -> Result<Value, String> {
        block(self.0.call(
            "api",
            json!({
                "route": "/hosts/devices", "expected": expected,
                "init": {"method": "POST", "body": body}
            }),
        ))
    }
    fn model_token(&self, user_id: &str) -> Result<Value, String> {
        block(self.0.call("modelToken", json!({"user_id": user_id})))
    }
}
/// Serialize changes to the sign-in lent to a shared Host. Each control
/// request borrows its own desktop, never whichever UI connected last.
/// The reader remains free to answer callbacks while a blocking worker runs.
#[derive(Default)]
struct Desktops(Vec<(uuid::Uuid, Arc<AppPerson>)>);

impl Desktops {
    fn detach(&mut self, id: uuid::Uuid, host: &ServerService) {
        self.0.retain(|(key, app)| *key != id && !app.0.is_closed());
        host.set_person(self.0.last().map(|(_, app)| app.clone() as Arc<dyn Person>));
    }

    fn dispatch(
        &mut self,
        id: uuid::Uuid,
        peer: Peer,
        host: &Arc<ServerService>,
        method: &str,
        params: &Value,
    ) -> Result<Value, String> {
        let mut app = AppPerson(peer, None);
        let session = app.session();
        self.0.retain(|(key, app)| *key != id && !app.0.is_closed());
        let fallback = self.0.last().map(|(_, app)| app.clone() as Arc<dyn Person>);
        let other = self.0.last().and_then(|(_, app)| app.1.as_ref());
        if let Some(other) = other {
            if method == "stopSharing" {
                host.set_person(fallback);
                // A sign-out is local to the departing client.
                return Ok(json!(true));
            }
            if session.as_ref().is_none_or(|s| {
                s.user_id != other.user_id
                    || s.api_base_url.trim_end_matches('/')
                        != other.api_base_url.trim_end_matches('/')
            }) {
                host.set_person(fallback);
                return Err("Another sign-in is using this Host.".into());
            }
        }
        if let Some(session) = session {
            if method == "configure"
                && params["apiBase"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_end_matches('/')
                    != session.api_base_url.trim_end_matches('/')
            {
                host.set_person(fallback);
                return Err("The sign-in changed.".into());
            }
            app.1 = Some(session);
            let app = Arc::new(app);
            self.0.push((id, app.clone()));
            host.set_person(Some(app));
        } else {
            host.set_person(fallback);
        }
        host.call(method, params)
    }
}

/// Waits for `future` from a host method's blocking thread.
fn block<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
        Err(_) => super::remote::runtime().block_on(future),
    }
}

fn write_private(file: &Path, content: &str) -> std::io::Result<()> {
    super::identity::save_private(file, content.as_bytes()).map_err(std::io::Error::other)
}

/// Serves `host` on its control socket until `shutdown` is asked for.
pub async fn serve(
    dir: PathBuf,
    host: Arc<ServerService>,
    shutdown: mpsc::UnboundedSender<()>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(&dir)?;
    let _ = platform_fs::set_private_dir_permissions(&dir);
    let (socket, token_file) = paths(&dir);
    let token = {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    };
    let listener = local_ipc::Listener::bind(&socket).await?;
    // Publish the token only after the listener and endpoint file are ready, so
    // callers waiting on `token_file` can immediately connect without racing.
    write_private(&token_file, &token)?;
    let desktops = Arc::new(Mutex::new(Desktops::default()));
    let peers: Arc<Mutex<Vec<Peer>>> = Arc::default();
    {
        let peers = peers.clone();
        host.set_notify(Arc::new(move |event, data| {
            for peer in peers.lock().unwrap().iter() {
                peer.emit(event, data.clone());
            }
        }));
    }
    loop {
        let mut stream = listener.accept().await?;
        if peers
            .lock()
            .unwrap()
            .iter()
            .filter(|p| !p.is_closed())
            .count()
            >= MAX_CLIENTS
        {
            continue;
        }
        let desktops = desktops.clone();
        peers.lock().unwrap().retain(|peer| !peer.is_closed());
        let (host, token, peers, shutdown) =
            (host.clone(), token.clone(), peers.clone(), shutdown.clone());
        tokio::spawn(async move {
            let mut hello = Vec::new();
            let mut reader = BufReader::new(&mut stream);
            let read =
                tokio::time::timeout(HELLO_TIMEOUT, reader.read_until(b'\n', &mut hello)).await;
            let rest = reader.buffer().to_vec();
            drop(reader);
            if !matches!(read, Ok(Ok(n)) if n > 0 && n <= 4096) {
                return;
            }
            let Ok(hello) = serde_json::from_slice::<Value>(&hello) else {
                return;
            };
            let presented = hello["token"].as_str().unwrap_or_default();
            let same = presented.len() == token.len()
                && presented
                    .bytes()
                    .zip(token.bytes())
                    .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                    == 0;
            if hello["type"] != "hello" || !same {
                return;
            }
            let desktop = hello["role"] == "desktop";
            let maintenance = hello["role"] == "key-maintenance";
            if stream.write_all(b"{\"type\":\"welcome\"}\n").await.is_err() {
                return;
            }
            let id = uuid::Uuid::new_v4();
            let (ready, receiver) = tokio::sync::watch::channel(None::<Peer>);
            let callers = desktops.clone();
            let calls = host.clone();
            let handler: Handler = Arc::new(move |method, params| {
                let mut receiver = receiver.clone();
                let callers = callers.clone();
                let (host, shutdown) = (calls.clone(), shutdown.clone());
                Box::pin(async move {
                    // The CLI can request rotation for the exact device ID
                    // only while a signed-in desktop is lending its session.
                    if maintenance && method == "rotateDeviceKey" {
                        return tokio::task::spawn_blocking(move || {
                            let _clients = callers.lock().unwrap();
                            host.call(&method, &params)
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                    // Other local clients may only observe.
                    if !desktop && method != "status" {
                        return Err("Unknown method.".into());
                    }
                    if method == "shutdown" {
                        let _ = shutdown.send(());
                        return Ok(json!(true));
                    }
                    let peer = receiver
                        .wait_for(Option::is_some)
                        .await
                        .map_err(|_| "Host disconnected.")?
                        .clone()
                        .unwrap();
                    tokio::task::spawn_blocking(move || {
                        if method == "status" || method == "sessionStatuses" {
                            return host.call(&method, &params);
                        }
                        let mut clients = callers.lock().unwrap();
                        if peer.is_closed() {
                            return Err("Host disconnected.".into());
                        }
                        clients.dispatch(id, peer, &host, &method, &params)
                    })
                    .await
                    .map_err(|e| e.to_string())?
                })
            });
            let left = host.clone();
            let peer = run_peer(stream, rest, handler, Arc::new(|_, _| {}), move || {
                if desktop {
                    tokio::task::spawn_blocking(move || {
                        desktops.lock().unwrap().detach(id, &left);
                    });
                }
            });
            ready.send_replace(Some(peer.clone()));
            peers.lock().unwrap().push(peer);
        });
    }
}

async fn connect_raw(socket: &Path) -> std::io::Result<local_ipc::Stream> {
    local_ipc::connect(socket).await
}

/// Connects as the App (or another local client); fails when no host listens.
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
        .map_err(|_| "Host service did not answer.".to_owned())?
        .map_err(|e| e.to_string())?;
    let rest = reader.buffer().to_vec();
    drop(reader);
    let welcome: Value = serde_json::from_slice(&welcome).unwrap_or_default();
    if welcome["type"] != "welcome" {
        return Err("Host service refused this client.".into());
    }
    Ok(run_peer(stream, rest, handler, events, on_close))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/control.rs"]
mod integration_tests;
