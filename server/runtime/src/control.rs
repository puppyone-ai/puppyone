//! Authenticate the local control socket and attach the active desktop session.
use super::service::{Person, PersonSession, ServerService};
use crate::platform::{fs as platform_fs, local_ipc};
use po_transport::control::{HELLO_TIMEOUT, Handler, Peer, run_peer};
pub use po_transport::control::{SERVER_PROTOCOL, connect, paths};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
};

const MAX_CLIENTS: usize = 4;

/// The App as the Server's [`Person`]: its session and device routes.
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
        if !super::service::is_registration_route(route) {
            return Err("This route is not available to the Server.".into());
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
/// Serialize changes to the sign-in lent to a shared Server. Each control
/// request borrows its own desktop, never whichever UI connected last.
/// The reader remains free to answer callbacks while a blocking worker runs.
#[derive(Default)]
struct Desktops(Vec<(uuid::Uuid, Arc<AppPerson>)>);

impl Desktops {
    fn detach(&mut self, id: uuid::Uuid, server: &ServerService) {
        self.0.retain(|(key, app)| *key != id && !app.0.is_closed());
        server.set_person(self.0.last().map(|(_, app)| app.clone() as Arc<dyn Person>));
    }

    fn dispatch(
        &mut self,
        id: uuid::Uuid,
        peer: Peer,
        server: &Arc<ServerService>,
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
                server.set_person(fallback);
                // A sign-out is local to the departing client.
                return Ok(json!(true));
            }
            if session.as_ref().is_none_or(|s| {
                s.user_id != other.user_id
                    || s.api_base_url.trim_end_matches('/')
                        != other.api_base_url.trim_end_matches('/')
            }) {
                server.set_person(fallback);
                return Err("Another sign-in is using this Server.".into());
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
                server.set_person(fallback);
                return Err("The sign-in changed.".into());
            }
            app.1 = Some(session);
            let app = Arc::new(app);
            self.0.push((id, app.clone()));
            server.set_person(Some(app));
        } else {
            server.set_person(fallback);
        }
        server.call(method, params)
    }
}

/// Waits for `future` from a Server method's blocking thread.
fn block<T>(future: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
        Err(_) => super::relay::runtime().block_on(future),
    }
}

fn write_private(file: &Path, content: &str) -> std::io::Result<()> {
    super::identity::save_private(file, content.as_bytes()).map_err(std::io::Error::other)
}

/// Serves `server` on its control socket until `shutdown` is asked for.
pub async fn serve(
    dir: PathBuf,
    server: Arc<ServerService>,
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
        server.set_notify(Arc::new(move |event, data| {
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
        let (server, token, peers, shutdown) = (
            server.clone(),
            token.clone(),
            peers.clone(),
            shutdown.clone(),
        );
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
            if hello["role"] == "headless-apps" {
                if rest.is_empty()
                    && let Some(handler) = server.local_apps()
                    && stream.write_all(b"{\"type\":\"apps-v2\"}\n").await.is_ok()
                {
                    crate::app_session::serve(stream, handler, "local".to_owned(), u64::MAX, false)
                        .await;
                }
                return;
            }
            if stream.write_all(b"{\"type\":\"welcome\"}\n").await.is_err() {
                return;
            }
            let id = uuid::Uuid::new_v4();
            let (ready, receiver) = tokio::sync::watch::channel(None::<Peer>);
            let callers = desktops.clone();
            let calls = server.clone();
            let handler: Handler = Arc::new(move |method, params| {
                let mut receiver = receiver.clone();
                let callers = callers.clone();
                let (server, shutdown) = (calls.clone(), shutdown.clone());
                Box::pin(async move {
                    // The CLI can request rotation for the exact device ID
                    // only while a signed-in desktop is lending its session.
                    if maintenance && method == "rotateDeviceKey" {
                        return tokio::task::spawn_blocking(move || {
                            let _clients = callers.lock().unwrap();
                            server.call(&method, &params)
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
                        .map_err(|_| "Server disconnected.")?
                        .clone()
                        .unwrap();
                    tokio::task::spawn_blocking(move || {
                        if method == "status" || method == "sessionStatuses" {
                            return server.call(&method, &params);
                        }
                        let mut clients = callers.lock().unwrap();
                        if peer.is_closed() {
                            return Err("Server disconnected.".into());
                        }
                        clients.dispatch(id, peer, &server, &method, &params)
                    })
                    .await
                    .map_err(|e| e.to_string())?
                })
            });
            let left = server.clone();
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

#[cfg(test)]
#[path = "../../../tests/regression/server/integration/po_server_runtime/control.rs"]
mod integration_tests;
