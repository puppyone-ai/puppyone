//! The access side (`host-ssh-client.mjs`, `remote-host-client.mjs`): folders
//! on the owner's other computers. One SSH connection per folder inside a
//! Cloud byte tunnel; for each connection a fresh Ed25519 key, a five-minute
//! certificate from the Cloud for that device, and the host key checked
//! against the one the Cloud registered. The Cloud relays bytes it cannot
//! read. Reads may retry a lost connection; a mutation is sent once and an
//! uncertain result is reported, never replayed.
use super::{
    lines::{FilesClient, HostError},
    protocol::{Capability, MAX_TUNNEL_CHUNK_BYTES, Request},
    ssh::{Access, new_key, public_line},
};
use crate::cloud::auth::{
    Broker, Cancellation, Error as AuthError,
    model::{ApiRequest, Binding},
};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};

/// The runtime the access side's connections live on. Callers outside it
/// (the editor's workers) wait on it with `block_on`.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("puppyone-hosts")
            .enable_all()
            .build()
            .expect("hosts runtime")
    })
}

fn uuid(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|id| id.hyphenated().to_string() == value.to_lowercase())
        && value.len() == 36
}

/// One of the owner's computers in `GET /hosts`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub platform: String,
    /// "active" or "paused".
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub folders: Vec<Folder>,
}
/// A folder a computer offers, with what it allows.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default, deserialize_with = "known_capabilities")]
    pub capabilities: Vec<Capability>,
}
/// Capabilities this App knows; anything newer is ignored, never guessed.
fn known_capabilities<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Capability>, D::Error> {
    let values = Vec::<Value>::deserialize(d)?;
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}
impl Device {
    pub fn paused(&self) -> bool {
        self.state == "paused"
    }

    /// Resolve once for the file tree, tools and Agent. Explicit requests never
    /// drift to a sibling folder when an earlier grant disappears.
    pub fn resolve_folder(&self, requested: Option<&str>, need: Capability) -> Option<&Folder> {
        if !self.online || self.state != "active" {
            return None;
        }
        let mut eligible = self
            .folders
            .iter()
            .filter(|f| f.state == "active" && f.access().allows(need));
        match requested {
            Some(id) => eligible.find(|f| !id.is_empty() && f.id.eq_ignore_ascii_case(id)),
            None => eligible
                .clone()
                .find(|f| f.access().execution.agent)
                .or_else(|| eligible.next()),
        }
    }
}

impl Folder {
    pub fn access(&self) -> super::access::FolderAccess {
        super::access::FolderAccess::from_grants(&self.capabilities)
    }
    pub fn paused(&self) -> bool {
        self.state == "paused"
    }
    pub fn writable(&self) -> bool {
        self.access().write
    }
    pub fn agent(&self) -> bool {
        self.access().execution.agent
    }
}
/// The catalog's computers with valid identities; names are display text.
pub fn parse_catalog(value: &Value) -> Result<Vec<Device>, HostError> {
    let devices = value["devices"]
        .as_array()
        .ok_or_else(|| HostError::new("file_operation_failed"))?;
    Ok(devices
        .iter()
        .filter_map(|d| serde_json::from_value::<Device>(d.clone()).ok())
        .filter(|d| uuid(&d.id))
        .map(|mut d| {
            d.id = d.id.to_lowercase();
            d.name = d.name.trim().chars().take(120).collect();
            d.folders
                .retain(|f| uuid(&f.id) && !f.name.trim().is_empty());
            for folder in &mut d.folders {
                folder.id = folder.id.to_lowercase();
                folder.name = folder.name.trim().chars().take(120).collect();
            }
            d
        })
        .collect())
}

/// A WebSocket carrying the tunnel's bytes.
pub trait Socket:
    Stream<Item = Result<Message, SocketError>> + Sink<Message, Error = SocketError> + Unpin + Send
{
}
impl<T> Socket for T where
    T: Stream<Item = Result<Message, SocketError>>
        + Sink<Message, Error = SocketError>
        + Unpin
        + Send
{
}

/// What the Cloud does for the access side, as the signed-in account. Calls
/// block; the service runs them off its runtime's workers.
pub trait Cloud: Send + Sync {
    fn catalog(&self) -> Result<Value, HostError>;
    /// `POST /hosts/devices/{device}/ssh-certificate`.
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, HostError>;
    /// `DELETE /hosts/devices/{device}`: one of the owner's computers, removed.
    fn revoke(&self, device: &str) -> Result<Value, HostError>;
    /// The origin a tunnel uses when the certificate names no gateway.
    fn origin(&self) -> url::Url;
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, HostError>;
}

/// `normalize`: a Cloud refusal keeps its status; anything else is a lost network.
pub fn auth_failure(error: &AuthError) -> HostError {
    if super::status_client::removal_code(error).is_some() {
        // This computer was removed from the account: say so, not "folder unavailable".
        return HostError {
            code: "computer_removed".into(),
            status: 403,
            outcome_unknown: false,
        };
    }
    let status = match error {
        AuthError::Http(status)
        | AuthError::Service(status, _)
        | AuthError::Response(status, ..) => *status,
        AuthError::InvalidCredentials | AuthError::Expired => 401,
        AuthError::Unavailable
        | AuthError::Timeout
        | AuthError::Cancelled
        | AuthError::SessionChanged => 0,
        _ => 400,
    };
    let code = match status {
        0 => "network_unavailable",
        403 | 404 => "folder_unavailable",
        _ => "file_operation_failed",
    };
    HostError {
        code: code.into(),
        status,
        outcome_unknown: matches!(error, AuthError::OutcomeUnknown),
    }
}

/// The access side through the account's broker.
pub struct BrokerCloud {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub cancel: Cancellation,
}
impl Cloud for BrokerCloud {
    fn catalog(&self) -> Result<Value, HostError> {
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::GET,
            path: "/hosts".into(),
            query: vec![],
            body: None,
        };
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(|e| auth_failure(&e))
    }
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, HostError> {
        if !uuid(device) {
            return Err(HostError::new("invalid_request"));
        }
        let headers = super::status_client::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "ssh-certificate",
            device,
            &self.cancel,
        )
        .map_err(|e| auth_failure(&e))?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: format!("/hosts/devices/{device}/ssh-certificate"),
            query: vec![],
            body: Some(json!({ "public_key": public_key })),
        };
        let result = self.broker.request_scoped_with_headers(
            &self.binding,
            &request,
            &headers,
            &self.cancel,
        );
        if let Err(ref err) = result {
            super::status_client::note_caller_refusal(&self.binding, err);
        }
        result.map_err(|e| auth_failure(&e))
    }
    fn revoke(&self, device: &str) -> Result<Value, HostError> {
        if !uuid(device) {
            return Err(HostError::new("invalid_request"));
        }
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::DELETE,
            path: format!("/hosts/devices/{device}"),
            query: vec![],
            body: None,
        };
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(|e| auth_failure(&e))
    }
    fn origin(&self) -> url::Url {
        let api = url::Url::parse(self.binding.environment.api()).expect("validated API");
        url::Url::parse(&api.origin().ascii_serialization()).expect("origin")
    }
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, HostError> {
        let folder = url
            .path()
            .strip_prefix("/api/v1/hosts/folders/")
            .and_then(|rest| rest.strip_suffix("/tunnel"))
            .unwrap_or("");
        let headers = super::status_client::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "tunnel",
            folder,
            &self.cancel,
        )
        .map_err(|e| auth_failure(&e))?;
        let result =
            self.broker
                .host_tunnel_with_headers(&self.binding, url, &headers, &self.cancel);
        if let Err(ref err) = result {
            super::status_client::note_caller_refusal(&self.binding, err);
        }
        result
            .map(|socket| Box::new(socket) as Box<dyn Socket>)
            .map_err(|e| auth_failure(&e))
    }
}

/// Waits for the tunnel's `ready`; a refusal arrives as `{type: "error", code}`.
async fn ready(socket: &mut Box<dyn Socket>) -> Result<(), HostError> {
    let wait = async {
        while let Some(message) = socket.next().await {
            let Ok(Message::Text(text)) = message else {
                if message.is_err() {
                    break;
                }
                continue;
            };
            let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            return if frame["type"] == "ready" {
                Ok(())
            } else {
                Err(HostError::new(
                    frame["code"].as_str().unwrap_or("tunnel_unavailable"),
                ))
            };
        }
        Err(HostError::new("network_unavailable"))
    };
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .map_err(|_| HostError::new("device_offline"))?
}
/// The tunnel's binary messages as a byte stream (`socketStream`).
pub(super) fn bytes(socket: Box<dyn Socket>) -> tokio::io::DuplexStream {
    let (near, far) = tokio::io::duplex(256 * 1024);
    let (mut sink, mut source) = socket.split();
    let (mut read, mut write) = tokio::io::split(far);
    tokio::spawn(async move {
        while let Some(Ok(message)) = source.next().await {
            match message {
                Message::Binary(data) => {
                    if write.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = write.shutdown().await;
    });
    tokio::spawn(async move {
        let mut buffer = vec![0u8; MAX_TUNNEL_CHUNK_BYTES];
        loop {
            match read.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sink
                        .send(Message::Binary(buffer[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });
    near
}

/// A change on the other computer, or why the folder cannot be seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderEvent {
    /// Paths changed; `reset` asks for a rescan.
    Change { paths: Vec<String>, reset: bool },
    /// The computer is out of reach for now; watching resumes on its own.
    Offline(String),
    /// The folder is gone for this account (`folder_unavailable`, a denial).
    Unavailable(HostError),
}

/// Idle per-folder tunnels close automatically after 5 minutes without traffic
/// so shared computers with many folders never exhaust `MAX_TUNNELS_PER_DEVICE` (16).
pub const IDLE_TUNNEL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

struct SlotEntry {
    access: Arc<Access>,
    last_used: Instant,
}
type Slot = Arc<tokio::sync::Mutex<Option<SlotEntry>>>;
/// The access side's connections, one per folder.
pub struct Hosts {
    cloud: Arc<dyn Cloud>,
    slots: Mutex<HashMap<String, Slot>>,
    // Folder UUIDs are immutable within a deployment and account. Keep the
    // binding across tunnel eviction, for both the file and Agent channels.
    devices_by_folder: Mutex<HashMap<String, String>>,
    retry_delays: Vec<Duration>,
}
impl Hosts {
    pub fn new(cloud: Arc<dyn Cloud>) -> Arc<Self> {
        let hosts = Arc::new(Self {
            cloud,
            slots: Mutex::default(),
            devices_by_folder: Mutex::default(),
            retry_delays: vec![Duration::from_millis(250), Duration::from_secs(1)],
        });
        Self::spawn_idle_reaper(Arc::downgrade(&hosts));
        hosts
    }
    fn spawn_idle_reaper(weak: Weak<Self>) {
        if cfg!(test) {
            return;
        }
        runtime().spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await;
            loop {
                interval.tick().await;
                let Some(hosts) = weak.upgrade() else {
                    break;
                };
                hosts.evict_idle_tunnels(IDLE_TUNNEL_TIMEOUT).await;
            }
        });
    }
    /// Closes and removes any cached folder tunnel that has been unused for at
    /// least `max_idle` and has no active Channel 1 / Channel 2 borrows.
    pub async fn evict_idle_tunnels(&self, max_idle: Duration) -> usize {
        let entries: Vec<(String, Slot)> = self
            .slots
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut evicted = 0;
        let now = Instant::now();
        for (_folder, slot) in entries {
            let mut guard = slot.lock().await;
            let should_evict = guard.as_ref().is_some_and(|entry| {
                entry.access.is_closed()
                    || (now.saturating_duration_since(entry.last_used) >= max_idle
                        && Arc::strong_count(&entry.access) == 1)
            });
            if should_evict && let Some(entry) = guard.take() {
                entry.access.close().await;
                evicted += 1;
            }
        }
        evicted
    }
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Cloud) -> Result<T, HostError> + Send + 'static,
    ) -> Result<T, HostError> {
        let cloud = self.cloud.clone();
        tokio::task::spawn_blocking(move || work(cloud.as_ref()))
            .await
            .map_err(|_| HostError::new("network_unavailable"))?
    }
    /// The owner's computers and what each offers.
    pub async fn catalog(&self) -> Result<Vec<Device>, HostError> {
        let value = self.blocking(|cloud| cloud.catalog()).await?;
        parse_catalog(&value)
    }
    /// `host:revoke-device`: the computer leaves the owner's computers.
    pub async fn revoke(&self, device: &str) -> Result<(), HostError> {
        let device = device.to_owned();
        self.blocking(move |cloud| cloud.revoke(&device))
            .await
            .map(|_| ())
    }
    /// Bind the exact target before passing a folder-only handle to a client.
    /// A new login uses a new pool. Reconnection must never change devices.
    pub fn bind_folder(&self, device: &str, folder: &str) -> Result<(), HostError> {
        if !uuid(device) || !uuid(folder) {
            return Err(HostError::new("invalid_request"));
        }
        let mut bindings = self.devices_by_folder.lock().unwrap();
        let owner = bindings
            .entry(folder.to_ascii_lowercase())
            .or_insert_with(|| device.to_ascii_lowercase());
        if !owner.eq_ignore_ascii_case(device) {
            return Err(HostError::new("folder_unavailable"));
        }
        Ok(())
    }

    async fn connect(&self, folder: &str) -> Result<Access, HostError> {
        let devices = self.catalog().await?;
        let mut owners = devices
            .iter()
            .filter(|d| d.folders.iter().any(|f| f.id == folder));
        let device = owners
            .next()
            .ok_or_else(|| HostError::new("folder_unavailable"))?;
        if !device.online {
            return Err(HostError::new("device_offline"));
        }
        if owners.next().is_some()
            || device
                .resolve_folder(Some(folder), Capability::Read)
                .is_none()
        {
            return Err(HostError::new("folder_unavailable"));
        }
        self.bind_folder(&device.id, folder)?;
        let key = new_key();
        let (id, line) = (device.id.clone(), public_line(&key));
        let issued = self
            .blocking(move |cloud| cloud.certificate(&id, &line))
            .await?;
        let (Some(certificate), Some(host_key)) =
            (issued["certificate"].as_str(), issued["host_key"].as_str())
        else {
            return Err(HostError::new("folder_unavailable"));
        };
        let base = issued["gateway_url"]
            .as_str()
            .filter(|v| !v.is_empty())
            .and_then(|v| url::Url::parse(v).ok())
            .unwrap_or_else(|| self.cloud.origin());
        let mut url = base
            .join(&format!("/api/v1/hosts/folders/{folder}/tunnel"))
            .map_err(|_| HostError::new("tunnel_unavailable"))?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|_| HostError::new("tunnel_unavailable"))?;
        let mut socket = self.blocking(move |cloud| cloud.tunnel(&url)).await?;
        ready(&mut socket).await?;
        Access::connect(bytes(socket), folder, key, certificate, host_key).await
    }
    /// The folder's open connection, or a new one.
    pub async fn access(&self, folder: &str) -> Result<Arc<Access>, HostError> {
        if !uuid(folder) {
            return Err(HostError::new("invalid_request"));
        }
        let folder = folder.to_lowercase();
        let slot = self
            .slots
            .lock()
            .unwrap()
            .entry(folder.clone())
            .or_default()
            .clone();
        let mut current = slot.lock().await;
        if let Some(open) = current.as_mut().filter(|e| !e.access.is_closed()) {
            open.last_used = Instant::now();
            return Ok(open.access.clone());
        }
        let access = Arc::new(self.connect(&folder).await?);
        *current = Some(SlotEntry {
            access: access.clone(),
            last_used: Instant::now(),
        });
        Ok(access)
    }
    pub async fn files(&self, folder: &str) -> Result<FilesClient, HostError> {
        self.access(folder).await?.files().await
    }
    /// Channel 1 (`puppyone-agent-session`) over the folder's shared SSH connection.
    pub async fn agent_session(
        &self,
        folder: &str,
    ) -> Result<super::agent_session::RemoteAgentSessionClient, HostError> {
        self.access(folder).await?.agent_session().await
    }
    /// Ends the folder's connection; the next use makes a new one.
    pub fn close(&self, folder: &str) {
        let slot = self.slots.lock().unwrap().remove(&folder.to_lowercase());
        if let Some(slot) = slot {
            runtime().spawn(async move {
                if let Some(entry) = slot.lock().await.take() {
                    entry.access.close().await;
                }
            });
        }
    }
    pub fn close_all(&self) {
        let folders: Vec<String> = self.slots.lock().unwrap().keys().cloned().collect();
        for folder in folders {
            self.close(&folder);
        }
    }
    /// One file request. Reads retry a lost connection or a slow host twice;
    /// a mutation is sent once.
    pub async fn request(&self, folder: &str, request: &Request) -> Result<Value, HostError> {
        let attempts = if request.mutating() {
            1
        } else {
            self.retry_delays.len() + 1
        };
        let mut last = HostError::new("network_unavailable");
        for attempt in 0..attempts {
            let outcome = match self.files(folder).await {
                Ok(files) => files.request(request).await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let retry = matches!(error.status, 0 | 502 | 504) && attempt + 1 < attempts;
                    last = error;
                    if !retry {
                        break;
                    }
                    self.close(folder);
                    tokio::time::sleep(self.retry_delays[attempt]).await;
                }
            }
        }
        Err(last)
    }
    /// Streams the folder's changes to `emit` until it returns false. A
    /// retryable outage reconnects with backoff and then asks for a rescan;
    /// a refusal ends the watch.
    pub async fn watch(&self, folder: &str, emit: impl Fn(FolderEvent) -> bool) {
        let delays = [500, 1000, 3000, 10_000].map(Duration::from_millis);
        let (mut attempt, mut missed) = (0usize, false);
        loop {
            let watching = match self.files(folder).await {
                Ok(files) => files.watch().await,
                Err(error) => Err(error),
            };
            let code = match watching {
                Ok((guard, mut events)) => {
                    // Changes made while this computer could not see the folder: rescan.
                    if missed
                        && !emit(FolderEvent::Change {
                            paths: vec![],
                            reset: true,
                        })
                    {
                        return;
                    }
                    while let Some(Some((paths, reset))) = events.recv().await {
                        attempt = 0;
                        if !emit(FolderEvent::Change { paths, reset }) {
                            drop(guard);
                            return;
                        }
                    }
                    drop(guard);
                    "device_offline".to_owned()
                }
                Err(error) if matches!(error.status, 401 | 403 | 404) => {
                    emit(FolderEvent::Unavailable(error));
                    return;
                }
                Err(error) => error.code,
            };
            missed = true;
            if !emit(FolderEvent::Offline(code)) {
                return;
            }
            tokio::time::sleep(delays[attempt.min(delays.len() - 1)]).await;
            attempt += 1;
        }
    }
}

#[cfg(test)]
mod integration_tests {
    use super::super::testing::{FOLDER, fake};
    use super::*;

    #[test]
    fn a_folder_cannot_change_devices_on_reconnect_or_cross_channels() {
        use super::super::testing::DEVICE;
        let other = "81470e89-f28e-46de-a978-60e7b9938c64";
        let temp = tempfile::tempdir().unwrap();
        let cloud = fake(temp.path().to_owned());
        let hosts = Hosts::new(cloud.clone());
        hosts.bind_folder(other, FOLDER).unwrap();
        hosts
            .bind_folder(&other.to_uppercase(), &FOLDER.to_uppercase())
            .unwrap();
        assert!(hosts.bind_folder(DEVICE, FOLDER).is_err());
        assert!(runtime().block_on(hosts.access(FOLDER)).is_err());
        assert!(cloud.tunnels.lock().unwrap().is_empty());
        let fresh = Hosts::new(cloud);
        runtime().block_on(fresh.access(FOLDER)).unwrap();
        assert!(fresh.bind_folder(other, FOLDER).is_err());
        fresh.close(FOLDER);
        assert!(fresh.bind_folder(other, FOLDER).is_err());
    }

    /// Opening a folder on another computer end to end, in memory: catalog,
    /// certificate, tunnel and SSH; one connection serves every request, and
    /// an offline computer or a refused tunnel says why.
    #[test]
    fn a_folder_on_another_computer_opens_through_the_cloud_tunnel() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        std::fs::write(root.join("note.md"), "hello").unwrap();
        let cloud = fake(root.clone());
        let hosts = Hosts::new(cloud.clone());
        runtime().block_on(async {
            let devices = hosts.catalog().await.unwrap();
            assert_eq!(devices.len(), 1);
            assert_eq!(
                devices[0].folders[0].capabilities,
                [
                    Capability::Read,
                    Capability::Write,
                    Capability::Shell,
                    Capability::Git
                ]
            );
            assert!(devices[0].folders[0].writable());
            // Git rides the files channel as named operations.
            let status = hosts
                .request(
                    FOLDER,
                    &Request::Git(super::super::git::GitRequest {
                        op: "status".into(),
                        ..Default::default()
                    }),
                )
                .await
                .unwrap();
            assert_eq!(status["isRepo"], false);
            let read = hosts
                .request(
                    FOLDER,
                    &Request::Read {
                        path: "note.md".into(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(read["content_base64"], "aGVsbG8=");
            hosts
                .request(
                    FOLDER,
                    &Request::Write {
                        path: "new.md".into(),
                        content_base64: "aGk=".into(),
                        expected_revision: Some(None),
                    },
                )
                .await
                .unwrap();
            assert_eq!(std::fs::read_to_string(root.join("new.md")).unwrap(), "hi");
            assert_eq!(
                *cloud.tunnels.lock().unwrap(),
                [format!(
                    "wss://api.puppyone.ai/api/v1/hosts/folders/{FOLDER}/tunnel"
                )]
            );
            hosts.close(FOLDER);
            *cloud.online.lock().unwrap() = false;
            let offline = hosts
                .request(
                    FOLDER,
                    &Request::List {
                        path: String::new(),
                    },
                )
                .await
                .unwrap_err();
            assert_eq!(offline.code, "device_offline");
            *cloud.online.lock().unwrap() = true;
            *cloud.refuse.lock().unwrap() = Some("device_busy");
            let busy = hosts
                .request(
                    FOLDER,
                    &Request::List {
                        path: String::new(),
                    },
                )
                .await
                .unwrap_err();
            assert_eq!((busy.code.as_str(), busy.status), ("device_busy", 503));
            assert!(hosts.access("../etc").await.is_err());
        });
    }

    /// A read survives a lost connection (it is asked again on a new one);
    /// a write is sent exactly once. A definite denial ends a watch.
    #[test]
    fn a_read_survives_a_lost_connection_and_a_write_is_sent_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        std::fs::write(root.join("note.md"), "hello").unwrap();
        let cloud = fake(root.clone());
        let hosts = Hosts::new(cloud.clone());
        runtime().block_on(async {
            *cloud.lose.lock().unwrap() = 2;
            let read = hosts
                .request(
                    FOLDER,
                    &Request::Read {
                        path: "note.md".into(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(read["content_base64"], "aGVsbG8=");
            assert_eq!(cloud.tunnels.lock().unwrap().len(), 3);
            hosts.close(FOLDER);
            cloud.tunnels.lock().unwrap().clear();
            *cloud.lose.lock().unwrap() = 1;
            let lost = hosts
                .request(
                    FOLDER,
                    &Request::Write {
                        path: "new.md".into(),
                        content_base64: "aGk=".into(),
                        expected_revision: Some(None),
                    },
                )
                .await
                .unwrap_err();
            assert_eq!(
                (lost.code.as_str(), lost.status),
                ("network_unavailable", 0)
            );
            assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
            assert!(!root.join("new.md").exists());
        });
        // A denial ends the watch for good.
        *cloud.refuse.lock().unwrap() = Some("folder_unavailable");
        let events = Mutex::new(Vec::new());
        runtime().block_on(hosts.watch(FOLDER, |event| {
            events.lock().unwrap().push(event);
            true
        }));
        let events = events.into_inner().unwrap();
        assert!(
            matches!(events.as_slice(), [FolderEvent::Unavailable(error)] if error.code == "folder_unavailable"),
            "{events:?}"
        );
    }

    /// A watch reports changes, and after the computer was out of reach it
    /// asks for a rescan; an unshared folder ends it.
    #[test]
    fn a_remote_watch_reports_changes_and_rescans_after_an_outage() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let cloud = fake(root.clone());
        let hosts = Hosts::new(cloud.clone());
        let (events, received) = std::sync::mpsc::channel();
        let watcher = hosts.clone();
        runtime().spawn(async move {
            watcher
                .watch(FOLDER, move |event| events.send(event).is_ok())
                .await
        });
        // The host begins every watch with a rescan.
        let first = received.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(
            matches!(first, FolderEvent::Change { reset: true, .. }),
            "{first:?}"
        );
        std::fs::write(root.join("changed.md"), "x").unwrap();
        // The change itself, or a rescan that covers it.
        let changed = received.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(
            matches!(&changed, FolderEvent::Change { paths, reset } if *reset || paths.iter().any(|p| p == "changed.md")),
            "{changed:?}"
        );
        hosts.close(FOLDER);
        let mut seen = Vec::new();
        while let Ok(event) = received.recv_timeout(Duration::from_secs(10)) {
            let reset = event
                == FolderEvent::Change {
                    paths: vec![],
                    reset: true,
                };
            seen.push(event);
            if reset {
                break;
            }
        }
        assert!(
            matches!(seen.first(), Some(FolderEvent::Offline(_))),
            "{seen:?}"
        );
        assert!(
            matches!(seen.last(), Some(FolderEvent::Change { reset: true, .. })),
            "{seen:?}"
        );
    }

    #[test]
    fn idle_tunnels_are_evicted_after_inactivity_and_reopened_on_demand() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let cloud = fake(root.clone());
        let hosts = Hosts::new(cloud.clone());
        runtime().block_on(async {
            // Open a tunnel on demand, then drop our borrowed handle.
            let access = hosts.access(FOLDER).await.unwrap();
            assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
            // While a caller still holds `access` (strong_count > 1), eviction keeps it open!
            assert_eq!(hosts.evict_idle_tunnels(Duration::ZERO).await, 0);
            drop(access);
            // Once idle with no active borrows, eviction closes and releases the slot.
            assert_eq!(hosts.evict_idle_tunnels(Duration::ZERO).await, 1);
            // Subsequent access reopens cleanly on demand.
            let _reopened = hosts.access(FOLDER).await.unwrap();
            assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
        });
    }
}
