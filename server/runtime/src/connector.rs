//! This computer's outbound device connection (`host-connector.mjs`): no
//! listening port. Each challenge is asked for with a device-signed request,
//! so it stays online with nobody signed in here. It serves byte tunnels,
//! each one SSH session that ends on this computer's SSH server; the Cloud
//! admits a tunnel for a folder and relays bytes it cannot read. The old
//! plaintext file, watch and execution frames are refused.
//!
//! Transport loss retries with backoff (1 s doubling to 15 s); a socket
//! silent for 30 s is dead. System sleep drops the socket at once and
//! nothing retries until the system wakes, which reconnects at once.
//! A definite revocation (close 4004 or a
//! `device_revoked` refusal) stops for good; close 4005 means the Cloud no
//! longer serves this protocol, so it stops until the App is updated.
use super::{
    identity::{DeviceIdentity, Owner},
    protocol::PROTOCOL_VERSION,
    registry::Registry,
    relay::{Socket, runtime},
    ssh::ServerSsh,
};
use po_transport::auth::Routes;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, future::BoxFuture};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::{Message, protocol::frame::coding::CloseCode};

pub const CLOSE_REVOKED: u16 = 4004;
pub const CLOSE_UNSUPPORTED: u16 = 4005;
const HEARTBEAT: Duration = Duration::from_secs(10);
const SILENT: Duration = Duration::from_secs(30);
const MAX_RETRY: Duration = Duration::from_secs(15);
const MAX_TUNNELS: usize = 16;
const TUNNEL_CHUNK: usize = 48 * 1024;
const MAX_FRAME_CHARACTERS: usize = 12 * 1024 * 1024;

/// How often the connection beats, how long silence lasts before it is
/// dead, and the first retry's wait (doubling to [`MAX_RETRY`]).
#[derive(Clone, Copy, Debug)]
struct Timing {
    heartbeat: Duration,
    silent: Duration,
    retry: Duration,
}
const TIMING: Timing = Timing {
    heartbeat: HEARTBEAT,
    silent: SILENT,
    retry: Duration::from_secs(1),
};

/// A challenge refusal: the status, and the Cloud's code and clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub status: u16,
    pub code: Option<String>,
    pub server_time: Option<i64>,
}
impl Refused {
    /// FastAPI returns detail, our API wrapper returns data. Only a specific,
    /// unambiguous revocation may retire a key. Never act on a generic 403.
    fn from_response(status: u16, body: &Value) -> Self {
        let mut details = ["detail", "data"]
            .into_iter()
            .map(|key| &body[key])
            .filter(|d| d["code"].is_string());
        let Some(detail) = details.next().filter(|_| details.next().is_none()) else {
            return Self {
                status,
                ..Default::default()
            };
        };
        Self {
            status,
            code: detail["code"].as_str().map(str::to_owned),
            server_time: detail["server_time"].as_i64(),
        }
    }
}
/// What the device connection asks of the Cloud; none of it is an account's.
pub trait Gateway: Send + Sync {
    /// `POST /hosts/devices/{device}/device-challenge`, signed by the device.
    fn challenge(&self, device: &str, body: Value) -> BoxFuture<'static, Result<Value, Refused>>;
    fn connect(&self, url: url::Url) -> BoxFuture<'static, Result<Box<dyn Socket>, String>>;
    /// `GET /hosts/ssh-authority`: the public keys user certificates are signed with.
    fn authorities(&self) -> BoxFuture<'static, Result<Vec<String>, String>>;
    fn deployment(&self) -> &str;
}

/// `deviceChallengeRequestPayload`.
pub fn challenge_payload(account: &str, device: &str, timestamp: i64) -> String {
    format!("puppyone-device-challenge-v1\n{account}\n{device}\n{timestamp}")
}
/// `deviceSocketUrl`: a gateway the challenge names must be in the same
/// host family and on the device's own path.
pub fn device_socket_url(
    deployment: &str,
    device: &str,
    connect: Option<&str>,
) -> Option<url::Url> {
    let mut url = match connect.filter(|c| !c.is_empty()) {
        Some(connect) => {
            let url = url::Url::parse(connect).ok()?;
            let origin = format!(
                "{}://{}",
                url.scheme(),
                &url[url::Position::BeforeHost..url::Position::AfterPort]
            );
            let family = po_transport::auth::model::Environment::new(
                &format!("{origin}/api/v1"),
                "https://puppyone.ai",
            )
            .is_ok();
            if !family
                || url.path() != format!("/api/v1/hosts/devices/{device}/connect")
                || url.query().is_some()
                || url.fragment().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            url
        }
        None => url::Url::parse(&format!("{deployment}/hosts/devices/{device}/connect")).ok()?,
    };
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    url.set_scheme(scheme).ok()?;
    Some(url)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Connecting,
    Online,
    Offline,
    /// The Cloud no longer serves this App's protocol.
    Outdated,
}
impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Connecting => "connecting",
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Outdated => "outdated",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub device: Option<String>,
    pub tunnels: usize,
    pub last_access: Option<String>,
}

/// System sleep: whether the system sleeps, and how many wakes so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Power {
    asleep: bool,
    wakes: u64,
}

/// How one connection ended.
enum Ended {
    Stopped,
    /// System sleep dropped it.
    Asleep,
    Revoked,
    Outdated,
    Lost {
        was_online: bool,
    },
}

struct Shared {
    screen_factory: Option<super::screen::Factory>,
    screen_policy: super::screen::Policy,
    viewing: std::sync::atomic::AtomicBool,
    gateway: Arc<dyn Gateway>,
    identity: Arc<DeviceIdentity>,
    registry: Arc<Registry>,
    status: Mutex<Status>,
    on_change: Box<dyn Fn(&Status) + Send + Sync>,
    on_revoked: Box<dyn Fn(&Owner) + Send + Sync>,
    hello: Value,
    /// Learned from the Cloud when this computer's clock is off.
    clock_offset: Mutex<i64>,
    timing: Timing,
    run: Mutex<Option<(u64, tokio::sync::watch::Sender<bool>)>>,
    next: std::sync::atomic::AtomicU64,
    power: tokio::sync::watch::Sender<Power>,
}
impl Shared {
    fn update(&self, change: impl FnOnce(&mut Status)) {
        let status = {
            let mut status = self.status.lock().unwrap();
            change(&mut status);
            status.clone()
        };
        (self.on_change)(&status);
    }
}

#[derive(Clone)]
pub struct Connector(Arc<Shared>);
impl Connector {
    pub fn new(
        gateway: Arc<dyn Gateway>,
        identity: Arc<DeviceIdentity>,
        registry: Arc<Registry>,
        app_version: &str,
        on_change: impl Fn(&Status) + Send + Sync + 'static,
        on_revoked: impl Fn(&Owner) + Send + Sync + 'static,
    ) -> Self {
        let version = Some(app_version)
            .filter(|v| {
                !v.is_empty()
                    && v.len() <= 64
                    && v.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
            })
            .unwrap_or("unknown");
        Self(Arc::new(Shared {
            screen_factory: None,
            screen_policy: Arc::new(|_| None),
            viewing: Default::default(),
            gateway,
            identity,
            registry,
            status: Mutex::default(),
            on_change: Box::new(on_change),
            on_revoked: Box::new(on_revoked),
            hello: json!({"protocol": PROTOCOL_VERSION, "boot_id": uuid::Uuid::new_v4().to_string(),
                "app_version": version}),
            clock_offset: Mutex::new(0),
            timing: TIMING,
            run: Mutex::new(None),
            next: Default::default(),
            power: tokio::sync::watch::channel(Power::default()).0,
        }))
    }
    pub(super) fn with_screen(
        mut self,
        factory: Option<super::screen::Factory>,
        policy: super::screen::Policy,
    ) -> Self {
        let shared = Arc::get_mut(&mut self.0).expect("unpublished connector");
        shared.screen_factory = factory;
        shared.screen_policy = policy;
        self
    }
    pub(super) fn viewing(&self) -> bool {
        self.0.viewing.load(std::sync::atomic::Ordering::Acquire)
    }
    pub(super) fn with_instance(mut self, boot_id: uuid::Uuid) -> Self {
        Arc::get_mut(&mut self.0)
            .expect("unpublished connector")
            .hello["boot_id"] = json!(boot_id);
        self
    }
    /// Tests: a faster beat, silence and first retry.
    #[cfg(test)]
    fn timed(mut self, timing: Timing) -> Self {
        Arc::get_mut(&mut self.0).expect("not yet shared").timing = timing;
        self
    }
    pub fn status(&self) -> Status {
        self.0.status.lock().unwrap().clone()
    }
    pub fn is_active(&self) -> bool {
        self.0.run.lock().unwrap().is_some()
    }
    /// Serves `owner`'s tunnels through `ssh` until stopped; transport
    /// failures retry with the same identity.
    pub fn connect(&self, owner: Owner, ssh: ServerSsh) {
        self.start(owner, Some(ssh));
    }

    /// The same authenticated device lease, with no listener for any tunnel.
    pub(super) fn announce(&self, owner: Owner) {
        self.start(owner, None);
    }

    fn start(&self, owner: Owner, ssh: Option<ServerSsh>) {
        self.stop();
        // Only a device registered for its account connects at all.
        if self.0.identity.key(&owner).is_err() {
            return;
        }
        let id = self
            .0
            .next
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (stop, stopped) = tokio::sync::watch::channel(false);
        *self.0.run.lock().unwrap() = Some((id, stop));
        let shared = self.0.clone();
        shared.update(|s| {
            s.state = State::Connecting;
            s.device = Some(owner.device_id.clone());
        });
        runtime().spawn(async move {
            let mut delay = shared.timing.retry;
            let mut power = shared.power.subscribe();
            loop {
                let ended = session(
                    &shared,
                    &owner,
                    ssh.as_ref(),
                    stopped.clone(),
                    power.clone(),
                )
                .await;
                let current = shared.run.lock().unwrap().as_ref().map(|(i, _)| *i) == Some(id);
                if !current {
                    return;
                }
                let was_online = match ended {
                    Ended::Stopped => return,
                    Ended::Revoked => {
                        *shared.run.lock().unwrap() = None;
                        shared.update(|s| *s = Status::default());
                        (shared.on_revoked)(&owner);
                        return;
                    }
                    Ended::Outdated => {
                        *shared.run.lock().unwrap() = None;
                        shared.update(|s| {
                            s.state = State::Outdated;
                            s.tunnels = 0;
                        });
                        return;
                    }
                    Ended::Lost { was_online } => was_online,
                    Ended::Asleep => false,
                };
                if was_online {
                    delay = shared.timing.retry;
                }
                shared.update(|s| {
                    s.state = State::Offline;
                    s.tunnels = 0;
                });
                let mut stopped = stopped.clone();
                let woke = tokio::select! {
                    woke = rest(&mut power, delay) => woke,
                    _ = stopped.changed() => false,
                };
                if *stopped.borrow() {
                    return;
                }
                // A wake starts the backoff over.
                delay = if woke {
                    shared.timing.retry
                } else {
                    (delay * 2).min(MAX_RETRY)
                };
                shared.update(|s| s.state = State::Connecting);
            }
        });
    }
    /// System sleep (`suspend`): drop the socket now rather than leave the
    /// Cloud to find it idle; nothing retries until [`Connector::wake`].
    pub fn suspend(&self) {
        if !self.is_active() {
            return;
        }
        self.0.power.send_modify(|p| p.asleep = true);
        self.0.update(|s| {
            s.state = State::Offline;
            s.tunnels = 0;
        });
    }
    /// Wake or a changed network (`wake`): reconnect at once instead of
    /// waiting out the backoff. A live connection is left alone.
    pub fn wake(&self) {
        if !self.is_active() {
            return;
        }
        self.0.power.send_modify(|p| {
            p.asleep = false;
            p.wakes += 1;
        });
    }
    /// Ends the connection and every tunnel it carried.
    pub fn stop(&self) {
        if let Some((_, stop)) = self.0.run.lock().unwrap().take() {
            let _ = stop.send(true);
        }
        self.0.update(|s| *s = Status::default());
    }
}

/// Waits out `delay` before the next attempt: while the system sleeps
/// there is no attempt at all, and a wake ends the wait at once (`true`).
async fn rest(power: &mut tokio::sync::watch::Receiver<Power>, delay: Duration) -> bool {
    let wakes = power.borrow_and_update().wakes;
    let deadline = tokio::time::Instant::now() + delay;
    loop {
        let now = *power.borrow_and_update();
        if now.wakes != wakes && !now.asleep {
            return true;
        }
        if now.asleep {
            if power.changed().await.is_err() {
                return false;
            }
            continue;
        }
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => return false,
            changed = power.changed() => {
                if changed.is_err() {
                    tokio::time::sleep_until(deadline).await;
                    return false;
                }
            }
        }
    }
}

/// Resolves once the system sleeps.
async fn asleep(power: &mut tokio::sync::watch::Receiver<Power>) {
    loop {
        if power.borrow_and_update().asleep {
            return;
        }
        if power.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

/// One connection: challenge, socket, `ready`, then tunnels until it ends
/// or the system sleeps.
async fn session(
    shared: &Arc<Shared>,
    owner: &Owner,
    ssh: Option<&ServerSsh>,
    mut stopped: tokio::sync::watch::Receiver<bool>,
    mut power: tokio::sync::watch::Receiver<Power>,
) -> Ended {
    let (socket, features) = tokio::select! {
        opened = open(shared, owner) => match opened {
            Ok(socket) => socket,
            Err(ended) => return ended,
        },
        _ = stopped.changed() => return Ended::Stopped,
        _ = asleep(&mut power) => return Ended::Asleep,
    };
    shared.update(|s| s.state = State::Online);
    serve(
        shared,
        owner,
        ssh,
        features,
        socket,
        &mut stopped,
        &mut power,
    )
    .await
}

/// The challenge, the socket and `ready` for this epoch.
struct GatewayFeatures {
    exec: bool,
    apps: bool,
}
async fn open(
    shared: &Arc<Shared>,
    owner: &Owner,
) -> Result<(Box<dyn Socket>, GatewayFeatures), Ended> {
    let lost = || Ended::Lost { was_online: false };
    let (account, device) = (owner.account_id.as_str(), owner.device_id.as_str());
    // A device-signed challenge request; once more with the Cloud's clock.
    let mut challenge = None;
    for attempt in 0..2 {
        let timestamp = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default())
            + *shared.clock_offset.lock().unwrap();
        let Ok(signature) = shared
            .identity
            .sign(owner, &challenge_payload(account, device, timestamp))
        else {
            // A caller and the listening Server share this key. A refusal on
            // the caller side may already have durably retired it.
            return Err(if shared.identity.retired(account) {
                Ended::Revoked
            } else {
                lost()
            });
        };
        let body = json!({"owner": account, "timestamp": timestamp, "signature": signature});
        match shared.gateway.challenge(device, body).await {
            Ok(value) => {
                challenge = Some(value);
                break;
            }
            Err(refused) => {
                if refused.status == 403 && refused.code.as_deref() == Some("device_revoked") {
                    return Err(Ended::Revoked);
                }
                if refused.status == 401
                    && refused.code.as_deref() == Some("device_clock_skew")
                    && attempt == 0
                    && let Some(server) = refused.server_time
                {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or_default();
                    *shared.clock_offset.lock().unwrap() = server - now;
                    continue;
                }
                return Err(lost());
            }
        }
    }
    let Some(challenge) = challenge else {
        return Err(lost());
    };
    let ids = [&challenge["challenge_id"], &challenge["epoch"]];
    let (Some(challenge_id), Some(epoch), Some(nonce)) = (
        ids[0].as_str().filter(|v| uuid::Uuid::parse_str(v).is_ok()),
        ids[1].as_str().filter(|v| uuid::Uuid::parse_str(v).is_ok()),
        challenge["nonce"].as_str(),
    ) else {
        return Err(lost());
    };
    let payload =
        format!("puppyone-device-v1\n{account}\n{device}\n{challenge_id}\n{epoch}\n{nonce}");
    let Ok(signature) = shared.identity.sign(owner, &payload) else {
        return Err(lost());
    };
    let Some(url) = device_socket_url(
        shared.gateway.deployment(),
        device,
        challenge["connect_url"].as_str(),
    ) else {
        return Err(lost());
    };
    let Ok(Ok(mut socket)) =
        tokio::time::timeout(Duration::from_secs(15), shared.gateway.connect(url)).await
    else {
        return Err(lost());
    };
    let mut hello = json!({"owner": account, "challenge_id": challenge_id, "epoch": epoch,
        "nonce": nonce, "signature": signature});
    for (key, value) in shared.hello.as_object().into_iter().flatten() {
        hello[key] = value.clone();
    }
    if socket
        .send(Message::Text(hello.to_string().into()))
        .await
        .is_err()
    {
        return Err(lost());
    }
    // `ready` for this epoch first; anything else ends the attempt.
    let ready = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    let frame: Value = serde_json::from_str(&text).unwrap_or_default();
                    return if frame["type"] == "ready" && frame["epoch"] == epoch {
                        Ok(GatewayFeatures {
                            exec: frame["device_exec"] == 1,
                            apps: frame["apps"] == 1,
                        })
                    } else {
                        Err(lost())
                    };
                }
                Some(Ok(Message::Close(frame))) => {
                    return Err(match frame.map(|f| u16::from(f.code)) {
                        Some(CLOSE_REVOKED) => Ended::Revoked,
                        Some(CLOSE_UNSUPPORTED) => Ended::Outdated,
                        _ => lost(),
                    });
                }
                Some(Ok(_)) => {}
                _ => return Err(lost()),
            }
        }
    })
    .await;
    Ok((socket, ready.map_err(|_| lost())??))
}

struct Tunnel {
    input: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
}

async fn serve(
    shared: &Arc<Shared>,
    owner: &Owner,
    ssh: Option<&ServerSsh>,
    features: GatewayFeatures,
    socket: Box<dyn Socket>,
    stopped: &mut tokio::sync::watch::Receiver<bool>,
    power: &mut tokio::sync::watch::Receiver<Power>,
) -> Ended {
    let online = Ended::Lost { was_online: true };
    let (mut sink, mut source) = socket.split();
    let (out, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let exec_supported = features.exec;
    if features.apps && ssh.is_some_and(|s| s.apps.is_some()) {
        let _ = out.send(json!({"type":"apps_ready"}));
    }
    let mut grants = ssh
        .filter(|_| exec_supported)
        .map(|server| server.device_grant.subscribe());
    if let Some(rx) = &mut grants
        && let Some(id) = rx.borrow_and_update().as_ref()
    {
        let _ = out.send(json!({"type":"exec_grant","grant":id}));
    }
    let mut screens = shared.screen_factory.map(|make| make());
    let mut tunnels: HashMap<String, Tunnel> = HashMap::new();
    let (ended_tx, mut ended_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut heard = Instant::now();
    let mut beat = tokio::time::interval(shared.timing.heartbeat);
    beat.tick().await;
    let ended = loop {
        tokio::select! {
            _ = stopped.changed() => break Ended::Stopped,
            _ = asleep(power) => break Ended::Asleep,
            _ = async { if let Some(rx) = &mut grants { let _ = rx.changed().await; } }, if grants.is_some() => {
                if let Some(rx) = &mut grants {
                    let _ = out.send(json!({"type":"exec_grant","grant":*rx.borrow_and_update()}));
                }
            }
            _ = beat.tick() => {
                if heard.elapsed() > shared.timing.silent {
                    break online;
                }
                let _ = out.send(json!({"type": "heartbeat"}));
            }
            Some(frame) = outgoing.recv() => {
                if sink.send(Message::Text(frame.to_string().into())).await.is_err() {
                    break online;
                }
            }
            Some(stream) = ended_rx.recv() => {
                if tunnels.remove(&stream).is_some() {
                    let _ = out.send(json!({"type": "tunnel_close", "stream": stream}));
                    shared.update(|s| s.tunnels = tunnels.len());
                }
            }
            message = source.next() => {
                heard = Instant::now();
                let text = match message {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(frame))) => {
                        break match frame.map(|f| u16::from(f.code)) {
                            Some(CLOSE_REVOKED) => Ended::Revoked,
                            Some(CLOSE_UNSUPPORTED) => Ended::Outdated,
                            _ => online,
                        };
                    }
                    Some(Ok(_)) => continue,
                    _ => break online,
                };
                if text.len() > MAX_FRAME_CHARACTERS {
                    break online;
                }
                let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                    break online;
                };
                match frame["type"].as_str() {
                    Some("heartbeat_ack") => {}
                    Some("screen") => {
                        let state=shared.clone();
                        let Some(screens) = screens.as_mut() else {
                            if let Some(id) = frame["stream"].as_str().filter(|s| uuid::Uuid::parse_str(s).is_ok()) {
                                let _ = out.send(json!({"type":"screen","stream":id,"data":{"type":"error","code":"disabled"}}));
                            }
                            continue;
                        };
                        screens.receive(owner,frame,&out,&shared.screen_policy,Arc::new(move |viewing| {
                            state.viewing.store(viewing,std::sync::atomic::Ordering::Release);
                            state.update(|_| {});
                        }));
                    }
                    Some("tunnel_open") => {
                        let stream = frame["stream"].as_str().unwrap_or_default().to_owned();
                        let device = frame.get("exec_grant").is_some();
                        let apps = frame.get("apps_caller").is_some();
                        if [apps,device,frame.get("folder_id").is_some()].into_iter().filter(|v|*v).count()!=1 {break online;}
                        let folder = frame[if apps {"apps_caller"} else if device {"exec_grant"} else {"folder_id"}].as_str().unwrap_or_default().to_owned();
                        let valid_stream = !stream.is_empty()
                            && stream.len() <= 64
                            && stream.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
                        if !valid_stream || uuid::Uuid::parse_str(&folder).is_err() || tunnels.contains_key(&stream) {
                            break online;
                        }
                        let refuse = |error: &str| json!({"type": "tunnel_refused", "stream": stream, "error": error});
                        let Some(ssh) = ssh else {
                            let _ = out.send(refuse("folder_unavailable"));
                            continue;
                        };
                        if tunnels.len() >= MAX_TUNNELS {
                            let _ = out.send(refuse("tunnel_limit"));
                            continue;
                        }
                        let Some(ssh) = (if apps {
                            features.apps.then(||ssh.apps_endpoint()).flatten()
                        } else if device && exec_supported {
                            ssh.device_endpoint(&folder)
                        } else if !device && ssh.shared(&folder) && shared.registry.resolve(owner, &folder).is_some() {
                            Some(ssh.clone())
                        } else { None }) else {
                            let _ = out.send(refuse("folder_unavailable"));
                            continue;
                        };
                        let (near, far) = tokio::io::duplex(256 * 1024);
                        let (input, mut inputs) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                        tunnels.insert(stream.clone(), Tunnel { input });
                        let _ = out.send(json!({"type": "tunnel_opened", "stream": stream}));
                        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                        shared.update(|s| {
                            s.tunnels = tunnels.len();
                            s.last_access = Some(now);
                        });
                        let (mut read, mut write) = tokio::io::split(near);
                        let (frames, name) = (out.clone(), stream.clone());
                        tokio::spawn(async move {
                            let mut buffer = vec![0u8; TUNNEL_CHUNK];
                            while let Ok(n) = read.read(&mut buffer).await {
                                if n == 0 {
                                    break;
                                }
                                let data = STANDARD.encode(&buffer[..n]);
                                if frames.send(json!({"type": "tunnel_data", "stream": name, "data": data})).is_err() {
                                    break;
                                }
                            }
                        });
                        tokio::spawn(async move {
                            while let Some(bytes) = inputs.recv().await {
                                if write.write_all(&bytes).await.is_err() {
                                    break;
                                }
                            }
                            let _ = write.shutdown().await;
                        });
                        let ended = ended_tx.clone();
                        tokio::spawn(async move {
                            ssh.serve(far, folder).await;
                            let _ = ended.send(stream);
                        });
                    }
                    Some("tunnel_data") => {
                        let tunnel = frame["stream"].as_str().and_then(|s| tunnels.get(s));
                        if let (Some(tunnel), Some(Ok(bytes))) =
                            (tunnel, frame["data"].as_str().map(|d| STANDARD.decode(d)))
                        {
                            let _ = tunnel.input.send(bytes);
                        }
                    }
                    Some("tunnel_close") => {
                        if let Some(stream) = frame["stream"].as_str() {
                            // Dropping the input ends the SSH session's bytes.
                            tunnels.remove(stream);
                            shared.update(|s| s.tunnels = tunnels.len());
                        }
                    }
                    // Plaintext relays are no longer served: only SSH, end to end.
                    Some("file") => {
                        let _ = out.send(json!({"type": "reply", "id": frame["id"], "error": "not_allowed"}));
                    }
                    Some("watch") => {
                        let _ = out.send(json!({"type": "event", "subscription": frame["subscription"],
                            "paths": [], "reset": true}));
                    }
                    Some("exec_open") => {
                        let _ = out.send(json!({"type": "exec_failed", "session": frame["session"],
                            "error": "not_allowed"}));
                    }
                    _ => {}
                }
            }
        }
    };
    drop(screens);
    tunnels.clear();
    let _ = sink
        .send(Message::Close(Some(
            tokio_tungstenite::tungstenite::protocol::CloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            },
        )))
        .await;
    ended
}

/// The device connection through the Cloud's own endpoints.
pub struct HttpGateway {
    deployment: String,
    routes: Routes,
}
impl HttpGateway {
    pub fn new(deployment: &str) -> Self {
        Self {
            deployment: deployment.trim_end_matches('/').to_owned(),
            routes: Routes::new().expect("HTTP client"),
        }
    }
}
impl Gateway for HttpGateway {
    fn challenge(&self, device: &str, body: Value) -> BoxFuture<'static, Result<Value, Refused>> {
        let url = format!(
            "{}/hosts/devices/{device}/device-challenge",
            self.deployment
        );
        let routes = self.routes.clone();
        Box::pin(async move {
            let url = url::Url::parse(&url).map_err(|_| Refused::default())?;
            let response = routes
                .client(&url)
                .post(url)
                .json(&body)
                .send()
                .await
                .map_err(|_| Refused::default())?;
            let status = response.status().as_u16();
            let body: Value = response.json().await.unwrap_or_default();
            if (200..300).contains(&status) {
                return Ok(body);
            }
            Err(Refused::from_response(status, &body))
        })
    }
    fn connect(&self, url: url::Url) -> BoxFuture<'static, Result<Box<dyn Socket>, String>> {
        let routes = self.routes.clone();
        Box::pin(async move {
            let socket = routes
                .websocket(&url, None, &[], Duration::from_secs(15))
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(socket) as Box<dyn Socket>)
        })
    }
    fn authorities(&self) -> BoxFuture<'static, Result<Vec<String>, String>> {
        let url = format!("{}/hosts/ssh-authority", self.deployment);
        let routes = self.routes.clone();
        Box::pin(async move {
            let url = url::Url::parse(&url).map_err(|_| "Invalid SSH authority address.")?;
            let response = routes
                .client(&url)
                .get(url)
                .send()
                .await
                .map_err(|_| "SSH authority unavailable.")?;
            if !response.status().is_success() {
                return Err(format!(
                    "SSH authority unavailable ({}).",
                    response.status()
                ));
            }
            let body: Value = response.json().await.map_err(|e| e.to_string())?;
            let keys: Vec<String> = body["keys"]
                .as_array()
                .map(|keys| {
                    keys.iter()
                        .filter_map(|k| k.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if keys.is_empty() {
                return Err("No SSH authority.".into());
            }
            Ok(keys)
        })
    }
    fn deployment(&self) -> &str {
        &self.deployment
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/server/integration/po_server_runtime/connector.rs"]
mod integration_tests;
