//! The access side (`host-ssh-client.mjs`, `remote-host-client.mjs`): folders
//! on the owner's other computers. One SSH connection per folder inside a
//! Cloud byte tunnel; for each connection a fresh Ed25519 key, a five-minute
//! certificate from the Cloud for that device, and the host key checked
//! against the one the Cloud registered. The Cloud relays bytes it cannot
//! read. Reads may retry a lost connection; a mutation is sent once and an
//! uncertain result is reported, never replayed.
use super::{
    lines::{FilesClient, ServerError},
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
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RelayRoute {
    pub instance_id: uuid::Uuid,
    pub epoch: uuid::Uuid,
}

/// One Machine, including a snapshot of its currently usable transports.
/// None denotes an older catalog. An empty list explicitly means no route.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Device {
    #[serde(default, deserialize_with = "relay_routes")]
    pub routes: Option<Vec<RelayRoute>>,
    /// Canonical DeviceId after catalog normalization.
    pub id: String,
    /// Replaceable authority address. Legacy catalogs used id for both.
    #[serde(default)]
    pub registration_id: String,
    pub name: String,
    #[serde(default)]
    pub platform: String,
    /// Provider association, never an authorization decision.
    #[serde(default)]
    pub managed_by: Option<String>,
    /// Absent on servers that cannot synchronize the inbound pause setting.
    #[serde(default)]
    pub inbound_paused: Option<bool>,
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
    #[serde(default)]
    pub exec_grant: Option<String>,
    /// Deployment rollout narrows the catalog; never a grant.
    #[serde(default)]
    pub client_disabled: Vec<String>,
}
/// A folder a computer offers, with what it allows.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Folder {
    pub id: String,
    /// Presentation only. Every access still resolves the exact folder ID.
    #[serde(default)]
    pub is_home: bool,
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
fn relay_routes<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<RelayRoute>>, D::Error> {
    let routes = Vec::<Value>::deserialize(d)?;
    Ok(Some(
        routes
            .into_iter()
            .filter(|r| r["kind"] == "relay")
            .filter_map(|r| serde_json::from_value(r).ok())
            .collect(),
    ))
}

impl Device {
    pub fn registration(&self) -> &str {
        if self.registration_id.is_empty() {
            &self.id
        } else {
            &self.registration_id
        }
    }

    pub fn matches_address(&self, id: &str) -> bool {
        self.id.eq_ignore_ascii_case(id) || self.registration().eq_ignore_ascii_case(id)
    }

    pub fn paused(&self) -> bool {
        self.state == "paused"
    }

    /// Offline path groups can still show known chats. This metadata must not
    /// be used to open a channel. resolve_folder rechecks liveness and consent.
    pub fn shared_paths(&self) -> impl Iterator<Item = &Folder> {
        self.folders
            .iter()
            .filter(|f| self.state == "active" && f.state == "active" && f.access().read)
    }

    /// Native paths are optional and may be unavailable until the first
    /// authorized listing. Keep even same-name siblings distinguishable.
    pub fn path_label(&self, folder: &Folder) -> String {
        let width = self
            .shared_paths()
            .filter(|p| p.id != folder.id && p.name.eq_ignore_ascii_case(&folder.name))
            .map(|p| {
                let common =
                    p.id.bytes()
                        .rev()
                        .zip(folder.id.bytes().rev())
                        .take_while(|(a, b)| a == b)
                        .count();
                (common + 1).max(4)
            })
            .max();
        match width {
            Some(n) => {
                let id = folder
                    .id
                    .get(folder.id.len().saturating_sub(n)..)
                    .unwrap_or(&folder.id);
                format!("{} · {id}", folder.name)
            }
            None => folder.name.clone(),
        }
    }

    /// Only active, readable projects belong in the computer picker.
    pub fn readable_projects(&self) -> impl Iterator<Item = &Folder> {
        self.shared_paths()
            .filter(|_| self.online && self.inbound_paused != Some(true))
    }

    /// Navigation has no implicit preference for a more powerful grant. Once
    /// remembered, a missing project requires another explicit user choice.
    pub fn entry_project(&self, remembered: Option<&str>) -> Option<&Folder> {
        if let Some(id) = remembered {
            return self.resolve_folder(Some(id), Capability::Read);
        }
        if let Some(home) = self.readable_projects().find(|p| p.is_home) {
            return Some(home);
        }
        let mut projects = self.readable_projects();
        let only = projects.next()?;
        projects.next().is_none().then_some(only)
    }

    /// Resolve once for the file tree, tools and Agent. Explicit requests never
    /// drift to a sibling folder when an earlier grant disappears.
    pub fn resolve_folder(&self, requested: Option<&str>, need: Capability) -> Option<&Folder> {
        use crate::workspace::machine::Operation;
        let eligible_folder = |folder: &&Folder| {
            if self.managed_by.is_some() || self.id.starts_with("vm:") {
                return self.online
                    && self.state == "active"
                    && folder.state == "active"
                    && folder.access().allows(need);
            }
            let id = &folder.id;
            self.availability(match need {
                Capability::Read => Operation::Read(id),
                Capability::Write => Operation::Write(id),
                Capability::Agent => Operation::Agent(id),
                Capability::Git => Operation::Git(id),
                Capability::Shell => Operation::Terminal(id),
            })
            .ready()
        };
        let mut eligible = self.folders.iter().filter(eligible_folder);
        match requested {
            Some(id) => self.exact_folder(id).filter(eligible_folder),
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
pub fn parse_catalog(value: &Value) -> Result<Vec<Device>, ServerError> {
    let devices = value["devices"]
        .as_array()
        .ok_or_else(|| ServerError::new("file_operation_failed"))?;
    let mut seen = std::collections::HashSet::new();
    Ok(devices
        .iter()
        .filter_map(|row| {
            let mut d = serde_json::from_value::<Device>(row.clone()).ok()?;
            if !uuid(&d.id)
                || d.state == "revoked"
                || row
                    .get("registration_id")
                    .is_some_and(|_| !d.registration_id.eq_ignore_ascii_case(&d.id))
            {
                return None;
            }
            d.id.make_ascii_lowercase();
            d.registration_id = d.id.clone();
            if let Some(identity) = row.get("device_id") {
                let id = identity.as_str()?;
                if id.starts_with("vm:") && id.len() > 3 {
                    d.managed_by = Some("cloud".into());
                    d.id = id.to_owned();
                } else {
                    if !uuid(id) || uuid::Uuid::parse_str(id).ok()?.is_nil() {
                        return None;
                    }
                    d.id = id.to_ascii_lowercase();
                }
            }
            seen.insert(d.id.clone()).then_some(d)
        })
        .map(|mut d| {
            if let Some(routes) = &mut d.routes {
                if !d.online {
                    routes.clear();
                }
                d.online &= !routes.is_empty();
            }
            d.name = d.name.trim().chars().take(120).collect();
            d.folders
                .retain(|f| uuid(&f.id) && !f.name.trim().is_empty());
            let personal_home =
                d.managed_by.is_none() && d.folders.iter().filter(|f| f.is_home).count() == 1;
            if d.client_disabled.iter().any(|key| key == "files") {
                d.folders.clear();
            }
            if d.client_disabled.iter().any(|key| key == "exec") {
                d.exec_grant = None;
            }
            for folder in &mut d.folders {
                folder.capabilities.retain(|cap| {
                    let key = match cap {
                        Capability::Agent => "agent",
                        Capability::Shell => "terminal",
                        Capability::Git => "git",
                        _ => return true,
                    };
                    !d.client_disabled.iter().any(|disabled| disabled == key)
                });
                folder.is_home &= personal_home;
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
    fn catalog(&self) -> Result<Value, ServerError>;
    /// `POST /hosts/devices/{device}/ssh-certificate`.
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError>;
    fn device_certificate(
        &self,
        _device: &str,
        _grant: &str,
        _key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    /// Older issuers cannot authorize Computer CLI. Never retry with a desktop key.
    fn exec_certificate(
        &self,
        _device: &str,
        _folder: &str,
        _public_key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    fn read_certificate(
        &self,
        _device: &str,
        _folder: &str,
        _public_key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    /// Signed revocation only. An earlier server may purge history on DELETE.
    fn revoke(&self, device: &str) -> Result<Value, ServerError>;
    /// The origin a tunnel uses when the certificate names no gateway.
    fn origin(&self) -> url::Url;
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, ServerError>;
}

/// `normalize`: a Cloud refusal keeps its status; anything else is a lost network.
pub fn auth_failure(error: &AuthError) -> ServerError {
    if super::status_client::removal_code(error).is_some() {
        // This computer was removed from the account: say so, not "folder unavailable".
        return ServerError {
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
    ServerError {
        code: code.into(),
        status,
        outcome_unknown: matches!(error, AuthError::OutcomeUnknown),
    }
}

/// A caller failure happens before the target even gets a chance to authorize a folder.
/// In particular a 403 here is not evidence that the folder was revoked.
pub fn caller_failure(error: AuthError) -> ServerError {
    let mut failure = auth_failure(&error);
    if super::status_client::removal_code(&error).is_some() {
        return failure;
    }
    failure.code = match error {
        AuthError::SecureStorage => "caller_identity",
        AuthError::Expired | AuthError::InvalidCredentials | AuthError::SessionChanged => {
            "caller_session"
        }
        _ if failure.status == 401 => "caller_session",
        _ if matches!(failure.status, 404 | 405 | 422) => "caller_protocol",
        _ if matches!(failure.status, 0 | 502..=504) => "caller_network",
        _ => "caller_registration",
    }
    .into();
    // Registration did not write a file. An ambiguous response concerns only the registration.
    failure.outcome_unknown = false;
    failure
}

/// The access side through the account's broker.
pub struct BrokerCloud {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub cancel: Cancellation,
}
impl BrokerCloud {
    /// Sign the action and target together. Never fall back to legacy DELETE
    /// on an older server, where it could also purge the computer's history.
    fn access(&self, device: &str, action: &str) -> Result<Value, ServerError> {
        if !uuid(device) {
            return Err(ServerError::new("invalid_request"));
        }
        let headers = super::status_client::caller_headers_for_account(
            &self.broker,
            &self.binding,
            &format!("{action}-access"),
            device,
            &self.cancel,
        )
        .map_err(|e| auth_failure(&e))?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: format!("/hosts/devices/{device}/access/{action}"),
            query: vec![],
            body: None,
        };
        let result = self.broker.request_scoped_with_headers(
            &self.binding,
            &request,
            &headers,
            &self.cancel,
        );
        if let Err(ref error) = result {
            super::status_client::note_signed_refusal(&self.broker, &self.binding, &headers, error);
        }
        result.map_err(|e| auth_failure(&e))
    }

    pub fn report_pause(&self, device: &str, paused: bool) -> Result<(), ServerError> {
        let result = self.access(device, if paused { "pause" } else { "resume" })?;
        if result["paused"] != paused {
            return Err(ServerError::new("invalid_response"));
        }
        Ok(())
    }

    fn issue(
        &self,
        device: &str,
        public_key: &str,
        folder: Option<(&str, super::computer::Purpose)>,
    ) -> Result<Value, ServerError> {
        use super::computer::Purpose;
        if !uuid(device) || folder.is_some_and(|(f, _)| !uuid(f)) {
            return Err(ServerError::new("invalid_request"));
        }
        let mut body = json!({ "public_key": public_key });
        let target = match folder {
            Some((id, purpose)) => {
                let field = match purpose {
                    Purpose::Read => "read_folder_id",
                    Purpose::Exec => "exec_folder_id",
                    Purpose::Device => "exec_grant",
                };
                body[field] = json!(id);
                format!("{}:{device}:{id}:{public_key}", purpose.prefix())
            }
            None => device.to_owned(),
        };
        let headers = super::status_client::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "ssh-certificate",
            &target,
            &self.cancel,
        )
        .map_err(caller_failure)?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: format!("/hosts/devices/{device}/ssh-certificate"),
            query: vec![],
            body: Some(body),
        };
        let result = self.broker.request_scoped_with_headers(
            &self.binding,
            &request,
            &headers,
            &self.cancel,
        );
        if let Err(ref err) = result {
            super::status_client::note_signed_refusal(&self.broker, &self.binding, &headers, err);
        }
        result.map_err(|e| auth_failure(&e))
    }
}

impl Cloud for BrokerCloud {
    fn catalog(&self) -> Result<Value, ServerError> {
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::GET,
            path: "/hosts".into(),
            query: vec![],
            body: None,
        };
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(|e| {
                let mut failure = auth_failure(&e);
                if let Some(code) = super::status_client::removal_code(&e) {
                    super::status_client::note_caller_refusal(&self.binding, &e);
                    failure.code = code.into();
                }
                failure
            })
    }
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError> {
        self.issue(device, public_key, None)
    }
    fn device_certificate(&self, device: &str, grant: &str, key: &str) -> Result<Value, ServerError> {
        self.issue(device, key, Some((grant, super::computer::Purpose::Device)))
    }

    fn exec_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(
            device,
            public_key,
            Some((folder, super::computer::Purpose::Exec)),
        )
    }

    fn read_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(
            device,
            public_key,
            Some((folder, super::computer::Purpose::Read)),
        )
    }

    fn revoke(&self, device: &str) -> Result<Value, ServerError> {
        let result = self.access(device, "revoke")?;
        if result["revoked"].as_bool().is_none() {
            return Err(ServerError::new("invalid_response"));
        }
        Ok(result)
    }
    fn origin(&self) -> url::Url {
        let api = url::Url::parse(self.binding.environment.api()).expect("validated API");
        url::Url::parse(&api.origin().ascii_serialization()).expect("origin")
    }
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, ServerError> {
        let device_scope;
        let folder = if let Some(id) = url
            .path()
            .strip_prefix("/api/v1/hosts/devices/")
            .and_then(|p| p.strip_suffix("/tunnel"))
        {
            device_scope = format!("device-exec-v1:{id}");
            &device_scope
        } else {
            url.path()
                .strip_prefix("/api/v1/hosts/folders/")
                .and_then(|rest| rest.strip_suffix("/tunnel"))
                .unwrap_or("")
        };
        let headers = super::status_client::caller_headers_for_account(
            &self.broker,
            &self.binding,
            "tunnel",
            folder,
            &self.cancel,
        )
        .map_err(caller_failure)?;
        let result =
            self.broker
                .host_tunnel_with_headers(&self.binding, url, &headers, &self.cancel);
        if let Err(ref err) = result {
            super::status_client::note_signed_refusal(&self.broker, &self.binding, &headers, err);
        }
        result
            .map(|socket| Box::new(socket) as Box<dyn Socket>)
            .map_err(|e| auth_failure(&e))
    }
}

/// Waits for the tunnel's `ready`; a refusal arrives as `{type: "error", code}`.
async fn ready(socket: &mut Box<dyn Socket>) -> Result<(), ServerError> {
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
                Err(ServerError::new(
                    frame["code"].as_str().unwrap_or("tunnel_unavailable"),
                ))
            };
        }
        Err(ServerError::new("network_unavailable"))
    };
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .map_err(|_| ServerError::new("device_timeout"))?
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
    Unavailable(ServerError),
}

/// Idle per-folder tunnels close automatically after 5 minutes without traffic
/// so shared computers with many folders never exhaust `MAX_TUNNELS_PER_DEVICE` (16).
pub const IDLE_TUNNEL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Immutable identity of an authorized folder connection. A live relay route alone
/// cannot justify reuse after a new registration, revision or rollout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FolderScope {
    registration: String,
    device: String,
    revision: i64,
    access: super::access::FolderAccess,
    route: Option<RelayRoute>,
}
impl FolderScope {
    fn resolve(device: &Device, folder: &str) -> Option<Self> {
        let grant = device.resolve_folder(Some(folder), Capability::Read)?;
        Some(Self {
            registration: device.registration().to_owned(),
            device: device.id.clone(),
            revision: grant.revision,
            access: grant.access(),
            route: device
                .routes
                .as_ref()
                .and_then(|routes| routes.first())
                .cloned(),
        })
    }
}

struct SlotEntry {
    scope: FolderScope,
    access: Arc<Access>,
    last_used: Instant,
}
#[derive(Default)]
struct FolderSlot {
    // Catalog changes must fence an in-progress dial without waiting for its lock.
    latest: Mutex<Option<FolderScope>>,
    open: tokio::sync::Mutex<Option<SlotEntry>>,
}
type Slot = Arc<FolderSlot>;
/// The access side's connections, one per folder.
pub struct ServerConnections {
    cloud: Arc<dyn Cloud>,
    slots: Mutex<HashMap<String, Slot>>,
    // Folder UUIDs are immutable within a deployment and account. Keep the
    // binding across tunnel eviction, for both the file and Agent channels.
    devices_by_folder: Mutex<HashMap<String, String>>,
    // In-memory hints belong to this login's connection pool only.
    display_paths: Mutex<HashMap<String, String>>,
    retry_delays: Vec<Duration>,
}
impl ServerConnections {
    pub fn new(cloud: Arc<dyn Cloud>) -> Arc<Self> {
        let hosts = Arc::new(Self {
            cloud,
            slots: Mutex::default(),
            devices_by_folder: Mutex::default(),
            display_paths: Mutex::default(),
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
            let mut guard = slot.open.lock().await;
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
        work: impl FnOnce(&dyn Cloud) -> Result<T, ServerError> + Send + 'static,
    ) -> Result<T, ServerError> {
        let cloud = self.cloud.clone();
        tokio::task::spawn_blocking(move || work(cloud.as_ref()))
            .await
            .map_err(|_| ServerError::new("network_unavailable"))?
    }
    /// The owner's computers and what each offers.
    pub async fn catalog(&self) -> Result<Vec<Device>, ServerError> {
        let value = self.blocking(|cloud| cloud.catalog()).await?;
        let devices = parse_catalog(&value)?;
        self.observe_catalog(&devices);
        Ok(devices)
    }
    /// A new route fences old cached SSH connections. A device's Path
    /// binding survives reconnect. Never wait for a slot opening this catalog.
    pub fn observe_catalog(&self, devices: &[Device]) {
        let slots = self.slots.lock().unwrap().clone();
        // A legacy tab may still be bound to the registration. Upgrade only
        // when this exact grant and folder are both present in this snapshot.
        let bindings = {
            let mut bindings = self.devices_by_folder.lock().unwrap();
            for d in devices
                .iter()
                .filter(|d| d.registration() != d.id && d.managed_by.is_none())
            {
                for folder in &d.folders {
                    if let Some(owner) = bindings.get_mut(&folder.id)
                        && owner.eq_ignore_ascii_case(d.registration())
                    {
                        owner.clone_from(&d.id);
                    }
                }
            }
            bindings.clone()
        };
        for (folder, slot) in slots {
            let mut owners = devices
                .iter()
                .filter(|d| d.folders.iter().any(|f| f.id == folder));
            let latest = owners
                .next()
                .filter(|d| bindings.get(&folder).is_none_or(|bound| bound == &d.id))
                .filter(|_| owners.next().is_none())
                .and_then(|d| FolderScope::resolve(d, &folder));
            let mut snapshot = slot.latest.lock().unwrap();
            *snapshot = latest;
            let Ok(mut current) = slot.open.try_lock() else {
                continue;
            };
            let keep = current.as_ref().map(|old| &old.scope) == snapshot.as_ref();
            if !keep && let Some(stale) = current.take() {
                runtime().spawn(async move {
                    stale.access.close().await;
                });
            }
        }
    }
    /// `host:revoke-device`: the computer leaves the owner's computers.
    pub async fn revoke(&self, device: &str) -> Result<(), ServerError> {
        let device = device.to_owned();
        self.blocking(move |cloud| cloud.revoke(&device))
            .await
            .map(|_| ())
    }
    /// Bind the exact target before passing a folder-only handle to a client.
    /// A new login uses a new pool. Reconnection must never change devices.
    pub fn bind_folder(&self, device: &str, folder: &str) -> Result<(), ServerError> {
        if !uuid(device) || !uuid(folder) {
            return Err(ServerError::new("invalid_request"));
        }
        let mut bindings = self.devices_by_folder.lock().unwrap();
        let owner = bindings
            .entry(folder.to_ascii_lowercase())
            .or_insert_with(|| device.to_ascii_lowercase());
        if !owner.eq_ignore_ascii_case(device) {
            return Err(ServerError::new("folder_unavailable"));
        }
        Ok(())
    }

    pub(super) async fn connect(
        &self,
        folder: &str,
        target: Option<&super::computer::Target>,
    ) -> Result<(Access, Option<FolderScope>), ServerError> {
        self.connect_for(folder, target, Capability::Read).await
    }

    async fn connect_for(
        &self,
        folder: &str,
        target: Option<&super::computer::Target>,
        need: Capability,
    ) -> Result<(Access, Option<FolderScope>), ServerError> {
        let devices = self.catalog().await?;
        let computer = target.is_some_and(|t| t.purpose == Purpose::Device);
        let mut owners = devices.iter().filter(|d| {
            if computer {
                d.exec_grant.as_deref() == Some(folder)
            } else {
                d.folders.iter().any(|f| f.id == folder)
            }
        });
        let device = owners
            .next()
            .ok_or_else(|| ServerError::new("folder_unavailable"))?;
        if !device.online {
            return Err(ServerError::new("device_offline"));
        }
        let scope = (!computer)
            .then(|| FolderScope::resolve(device, folder))
            .flatten();
        if owners.next().is_some()
            || (!computer && scope.as_ref().is_none_or(|s| !s.access.allows(need)))
        {
            return Err(ServerError::new("folder_unavailable"));
        }
        if target.is_some_and(|selected| !selected.matches(device, folder)) {
            return Err(ServerError::new("folder_unavailable"));
        }
        if !computer {
            self.bind_folder(&device.id, folder)?;
        }
        let key = new_key();
        let (id, line) = (device.registration().to_owned(), public_line(&key));
        use super::computer::Purpose;
        let scoped = target.map(|t| (folder.to_owned(), t.purpose));
        let issued = self
            .blocking(move |cloud| match scoped {
                Some((grant, Purpose::Device)) => cloud.device_certificate(&id, &grant, &line),
                Some((folder, Purpose::Exec)) => cloud.exec_certificate(&id, &folder, &line),
                Some((folder, Purpose::Read)) => cloud.read_certificate(&id, &folder, &line),
                None => cloud.certificate(&id, &line),
            })
            .await?;
        let (Some(certificate), Some(host_key)) =
            (issued["certificate"].as_str(), issued["host_key"].as_str())
        else {
            return Err(ServerError::new("folder_unavailable"));
        };
        if let Some(target) = target {
            // Reject a silent downgrade before opening a tunnel. The Host verifies
            // the CA signature, exact account and device during authentication.
            let cert = russh::keys::Certificate::from_openssh(certificate.trim())
                .map_err(|_| ServerError::new("not_allowed"))?;
            if !cert
                .key_id()
                .strip_prefix(target.purpose.prefix())
                .and_then(|key| key.strip_prefix(':'))
                .and_then(|key| key.split_once(':'))
                .is_some_and(|(owner, id)| !owner.is_empty() && id == folder)
                || !cert
                    .valid_principals()
                    .iter()
                    .any(|p| p == device.registration())
                || cert.public_key() != key.public_key().key_data()
            {
                return Err(ServerError::new("not_allowed"));
            }
        }
        let base = issued["gateway_url"]
            .as_str()
            .filter(|v| !v.is_empty())
            .and_then(|v| url::Url::parse(v).ok())
            .unwrap_or_else(|| self.cloud.origin());
        let path = if computer {
            format!("/api/v1/hosts/devices/{}/tunnel", device.registration())
        } else {
            format!("/api/v1/hosts/folders/{folder}/tunnel")
        };
        let mut url = base
            .join(&path)
            .map_err(|_| ServerError::new("tunnel_unavailable"))?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|_| ServerError::new("tunnel_unavailable"))?;
        let mut socket = self.blocking(move |cloud| cloud.tunnel(&url)).await?;
        ready(&mut socket).await?;
        let access = Access::connect(bytes(socket), folder, key, certificate, host_key).await?;
        Ok((access, scope))
    }
    /// The folder's open connection, or a new one.
    pub async fn access(&self, folder: &str) -> Result<Arc<Access>, ServerError> {
        self.access_for(folder, Capability::Read).await
    }

    async fn access_for(&self, folder: &str, need: Capability) -> Result<Arc<Access>, ServerError> {
        if !uuid(folder) {
            return Err(ServerError::new("invalid_request"));
        }
        let folder = folder.to_lowercase();
        let slot = self
            .slots
            .lock()
            .unwrap()
            .entry(folder.clone())
            .or_default()
            .clone();
        let mut current = slot.open.lock().await;
        if let Some(open) = current.as_mut().filter(|e| !e.access.is_closed()) {
            if slot.latest.lock().unwrap().as_ref() != Some(&open.scope) {
                if let Some(stale) = current.take() {
                    stale.access.close().await;
                }
                return Err(ServerError::new("folder_unavailable"));
            }
            if !open.scope.access.allows(need) {
                return Err(ServerError::new("folder_unavailable"));
            }
            open.last_used = Instant::now();
            return Ok(open.access.clone());
        }
        let (access, scope) = self.connect_for(&folder, None, need).await?;
        let scope = scope.ok_or_else(|| ServerError::new("folder_unavailable"))?;
        if slot.latest.lock().unwrap().as_ref() != Some(&scope) {
            access.close().await;
            return Err(ServerError::new("folder_unavailable"));
        }
        let access = Arc::new(access);
        *current = Some(SlotEntry {
            scope,
            access: access.clone(),
            last_used: Instant::now(),
        });
        Ok(access)
    }
    pub async fn files(&self, folder: &str) -> Result<FilesClient, ServerError> {
        self.access(folder).await?.files().await
    }
    /// Channel 1 (`puppyone-agent-session`) over the folder's shared SSH connection.
    pub async fn agent_session(
        &self,
        folder: &str,
    ) -> Result<super::agent_session::RemoteAgentSessionClient, ServerError> {
        self.access_for(folder, Capability::Agent)
            .await?
            .agent_session()
            .await
    }

    pub async fn terminal(
        &self,
        folder: &str,
        launcher: &str,
        cols: u16,
        rows: u16,
    ) -> Result<super::ssh::RemoteSession, ServerError> {
        self.access_for(folder, Capability::Shell)
            .await?
            .session(launcher, cols, rows)
            .await
    }
    /// Display only. Never interpret a peer's native path on this computer.
    pub fn display_path(&self, device: &str, folder: &str) -> Option<String> {
        let id = folder.to_ascii_lowercase();
        if !self
            .devices_by_folder
            .lock()
            .unwrap()
            .get(&id)?
            .eq_ignore_ascii_case(device)
        {
            return None;
        }
        self.display_paths.lock().unwrap().get(&id).cloned()
    }

    /// Ends the folder's connection; the next use makes a new one.
    pub fn close(&self, folder: &str) {
        self.display_paths
            .lock()
            .unwrap()
            .remove(&folder.to_ascii_lowercase());
        let slot = self.slots.lock().unwrap().remove(&folder.to_lowercase());
        if let Some(slot) = slot {
            runtime().spawn(async move {
                if let Some(entry) = slot.open.lock().await.take() {
                    entry.access.close().await;
                }
            });
        }
    }
    pub fn close_all(&self) {
        self.display_paths.lock().unwrap().clear();
        let folders: Vec<String> = self.slots.lock().unwrap().keys().cloned().collect();
        for folder in folders {
            self.close(&folder);
        }
    }
    /// One file request. Reads retry a lost connection or a slow host twice;
    /// a mutation is sent once.
    pub async fn request(&self, folder: &str, request: &Request) -> Result<Value, ServerError> {
        let attempts = if request.mutating() {
            1
        } else {
            self.retry_delays.len() + 1
        };
        let mut last = ServerError::new("network_unavailable");
        for attempt in 0..attempts {
            let outcome = async {
                self.access_for(folder, request.required_capability())
                    .await?
                    .files()
                    .await?
                    .request(request)
                    .await
            }
            .await;
            match outcome {
                Ok(value) => {
                    if matches!(request, Request::List { path } if path.is_empty()) {
                        let mut paths = self.display_paths.lock().unwrap();
                        let id = folder.to_ascii_lowercase();
                        if let Some(label) = value["display_path"].as_str().filter(|label| {
                            !label.trim().is_empty()
                                && label.len() <= 4096
                                && !label.chars().any(char::is_control)
                        }) {
                            paths.insert(id, label.to_owned());
                        } else {
                            paths.remove(&id);
                        }
                    }
                    return Ok(value);
                }
                Err(error) => {
                    let retry = !error.code.starts_with("caller_")
                        && matches!(error.status, 0 | 502 | 504)
                        && attempt + 1 < attempts;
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
                    "device_disconnected".to_owned()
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
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/remote.rs"]
mod integration_tests;
