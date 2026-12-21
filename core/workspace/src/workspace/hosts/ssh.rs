//! SSH that ends on the host (`transport.ssh`, `host-ssh-server.mjs`,
//! `host-ssh-client.mjs`). The Cloud admits a tunnel for one folder and
//! relays its bytes; everything else is decided at the two ends.
//!
//! The host: its identity is this device's registered Ed25519 key; a
//! client logs in only with an Ed25519 user certificate from the Cloud's SSH
//! authority, for this device (principal), for this computer's account (key
//! id `user:<account>`), valid now, with no critical options. The SSH user
//! is the folder, which must be the folder the tunnel was admitted for and
//! still shared here. It serves the `puppyone-files` subsystem, and shell,
//! pty and exec when an execution service is present; no forwarding of any
//! kind, no X11, no agent, no SFTP. Every request reads this computer's
//! consent again.
//!
//! The access side: a fresh Ed25519 key per connection, the certificate the
//! Cloud issued for it, and only the host key the Cloud registered for the
//! device — never trust on first use.
use super::{
    agent_session::{Channel1Handler, RemoteAgentSessionClient},
    files::{FileService, Folders},
    lines::{self, FilesClient, HostError},
    protocol::{AGENT_COMMAND, AGENT_SESSION_SUBSYSTEM, Capability, FILES_SUBSYSTEM},
};
use russh::{
    Channel, ChannelId,
    keys::{
        Certificate, PrivateKey, PublicKey,
        ssh_key::{self, certificate::CertType, private::Ed25519Keypair},
    },
    server::{self, Auth, Msg, Session},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite};

/// At most this many SSH connections at once on a host.
const MAX_CONNECTIONS: usize = 16;
/// Environment a client may set.
fn safe_env(name: &str) -> bool {
    matches!(name, "TERM" | "LANG" | "COLORTERM")
        || name
            .strip_prefix("LC_")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase()))
}

/// A fresh Ed25519 key.
pub fn new_key() -> PrivateKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("system randomness");
    PrivateKey::from(Ed25519Keypair::from_seed(&seed))
}
/// The key's public half as an OpenSSH line (`ssh-ed25519 AAAA…`).
pub fn public_line(key: &PrivateKey) -> String {
    key.public_key().to_openssh().unwrap_or_default()
}

/// `verifyUserCertificate`: a certificate the host accepts for `device`
/// and `account` at `now` (Unix seconds).
pub fn verify_certificate(
    certificate: &Certificate,
    authorities: &[PublicKey],
    device: &str,
    account: &str,
    now: u64,
) -> Result<(), &'static str> {
    if certificate.cert_type() != CertType::User {
        return Err("not a user certificate");
    }
    if certificate.public_key().algorithm() != ssh_key::Algorithm::Ed25519 {
        return Err("not an Ed25519 key");
    }
    let fingerprints: Vec<_> = authorities
        .iter()
        .filter(|ca| ca.key_data() == certificate.signature_key())
        .map(|ca| ca.fingerprint(ssh_key::HashAlg::Sha256))
        .collect();
    if fingerprints.is_empty() {
        return Err("Unknown certificate authority");
    }
    certificate
        .validate_at(now, fingerprints.iter())
        .map_err(|_| "invalid certificate")?;
    if !certificate.valid_principals().iter().any(|p| p == device) {
        return Err("certificate is for another device");
    }
    if certificate.key_id() != format!("user:{account}") {
        return Err("certificate is for another account");
    }
    if !certificate.critical_options().is_empty() {
        return Err("certificate carries critical options");
    }
    Ok(())
}

/// Who this host is: its account, its device id and its device key.
pub struct HostIdentity {
    pub account: String,
    pub device: String,
    pub key: PrivateKey,
}
/// The Cloud's SSH authorities (`GET /hosts/ssh-authority`); `refresh`
/// reads them again once, for an authority that rotated.
pub trait Authorities: Send + Sync {
    fn keys(&self, refresh: bool) -> Vec<PublicKey>;
}

/// One connection's folder, and how to end it.
type Open = (String, tokio::sync::watch::Sender<bool>);
/// One capability-gated channel (e.g. bridged Channel 1), and how to end it.
type OpenChannel = (String, Capability, tokio::sync::watch::Sender<bool>);
/// The host's SSH server.
#[derive(Clone)]
pub struct HostSsh {
    pub identity: Arc<HostIdentity>,
    pub authorities: Arc<dyn Authorities>,
    pub folders: Arc<dyn Folders>,
    pub files: Arc<FileService>,
    pub execution: Option<Arc<dyn super::exec::Execution>>,
    /// The folders' Git, where this computer can run it.
    pub git: Option<Arc<super::git::GitService>>,
    /// Local state directory holding the Window process's Channel 1 bridge
    /// socket (`agent-bridge.sock`) in Phase 1. Takes precedence over
    /// `agent_sessions` when set so Host never starts a second Agent runtime.
    pub agent_bridge_dir: Option<PathBuf>,
    /// Channel 1 structured Agent session daemon (`puppyone-agent-session`)
    /// used in tests and Phase 3.
    pub agent_sessions: Option<Arc<dyn Channel1Handler>>,
    connections: Arc<Mutex<HashMap<u64, Open>>>,
    channel_stops: Arc<Mutex<HashMap<u64, OpenChannel>>>,
    /// Terminals and Agents other computers run here now (`running`).
    running: Arc<Mutex<HashMap<u64, Running>>>,
    next: Arc<std::sync::atomic::AtomicU64>,
}
/// One terminal or Agent running here for another computer.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub session: String,
    pub folder_id: String,
    /// "shell" or "agent".
    pub kind: &'static str,
    pub launcher: String,
    pub tier: &'static str,
    pub started_at: String,
}
impl HostSsh {
    pub fn new(
        identity: Arc<HostIdentity>,
        authorities: Arc<dyn Authorities>,
        folders: Arc<dyn Folders>,
        execution: Option<Arc<dyn super::exec::Execution>>,
    ) -> Self {
        Self {
            files: Arc::new(FileService::new(folders.clone())),
            identity,
            authorities,
            folders,
            execution,
            git: None,
            agent_bridge_dir: None,
            agent_sessions: None,
            connections: Arc::default(),
            channel_stops: Arc::default(),
            running: Arc::default(),
            next: Arc::default(),
        }
    }
    fn allows(&self, folder: &str, capability: Option<Capability>) -> bool {
        self.folders.resolve(folder).is_some_and(|grant| {
            grant.active && capability.is_none_or(|c| grant.capabilities.contains(&c))
        })
    }
    /// The folders being reached now, one entry per connection.
    pub fn connections(&self) -> Vec<String> {
        self.connections
            .lock()
            .unwrap()
            .values()
            .map(|(folder, _)| folder.clone())
            .collect()
    }
    /// `enforce`: connections to a folder no longer shared here end now,
    /// and with them everything they started. Capability-gated channels
    /// (such as bridged Channel 1) also end immediately when their capability
    /// is revoked even if read access remains.
    pub fn enforce(&self, folder: &str) {
        {
            let stops = self.channel_stops.lock().unwrap();
            for (open, cap, stop) in stops.values() {
                if open == folder && !self.allows(folder, Some(*cap)) {
                    let _ = stop.send(true);
                }
            }
        }
        if !self.allows(folder, Some(Capability::Agent))
            && let Some(endpoint) = &self.agent_sessions
        {
            endpoint.revoke_remote(Some(folder), None);
        }
        if self.allows(folder, None) {
            return;
        }
        for (open, stop) in self.connections.lock().unwrap().values() {
            if open == folder {
                let _ = stop.send(true);
            }
        }
    }
    /// What runs here now for other computers.
    pub fn running(&self) -> Vec<Running> {
        self.running.lock().unwrap().values().cloned().collect()
    }
    /// Every connection ends (sharing stopped, or "Stop all").
    pub fn close_all(&self) {
        for (_, _, stop) in self.channel_stops.lock().unwrap().values() {
            let _ = stop.send(true);
        }
        for (_, stop) in self.connections.lock().unwrap().values() {
            let _ = stop.send(true);
        }
        if let Some(endpoint) = &self.agent_sessions {
            endpoint.revoke_remote(None, None);
        }
    }
    /// Serves one tunnel admitted for `folder` until it closes; `false`
    /// when it is refused at once.
    pub async fn serve<S>(&self, stream: S, folder: String) -> bool
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        if uuid::Uuid::parse_str(&folder).is_err()
            || !self.allows(&folder, None)
            || self.connections.lock().unwrap().len() >= MAX_CONNECTIONS
        {
            return false;
        }
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        self.connections
            .lock()
            .unwrap()
            .insert(id, (folder.clone(), stop));
        let config = Arc::new(server::Config {
            server_id: russh::SshId::Standard("SSH-2.0-PuppyOne-Host".into()),
            methods: russh::MethodSet::from(&[russh::MethodKind::PublicKey][..]),
            auth_rejection_time: Duration::from_millis(200),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![self.identity.key.clone()],
            inactivity_timeout: Some(Duration::from_secs(35)),
            ..Default::default()
        });
        let handler = Connection {
            host: self.clone(),
            folder,
            channels: HashMap::new(),
            ptys: HashMap::new(),
            env: HashMap::new(),
            sizes: HashMap::new(),
        };
        let served = match server::run_stream(config, stream, handler).await {
            Ok(session) => {
                // Dropping the session ends its channels, and so what they run.
                tokio::select! {
                    _ = session => {}
                    _ = stopped.changed() => {}
                }
                true
            }
            Err(_) => false,
        };
        self.connections.lock().unwrap().remove(&id);
        served
    }
}

/// One SSH connection to the host.
struct Connection {
    host: HostSsh,
    folder: String,
    channels: HashMap<ChannelId, Channel<Msg>>,
    ptys: HashMap<ChannelId, super::exec::Pty>,
    env: HashMap<ChannelId, Vec<(String, String)>>,
    /// The size of each running terminal, which a window change updates.
    sizes: HashMap<ChannelId, tokio::sync::watch::Sender<(u16, u16)>>,
}
impl Connection {
    fn allows(&self, capability: Capability) -> bool {
        self.host.allows(&self.folder, Some(capability))
    }
    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default()
    }
    /// Starts `run` on a session channel through the execution service.
    fn start(
        &mut self,
        id: ChannelId,
        run: super::exec::Run,
        capability: Capability,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let pty = self.ptys.get(&id).cloned();
        let needs_pty = !matches!(run, super::exec::Run::Command(_));
        let allowed = self.allows(Capability::Write)
            && self.allows(capability)
            && (pty.is_some() || !needs_pty);
        let Some(execution) = self.host.execution.clone().filter(|_| allowed) else {
            return session.channel_failure(id);
        };
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let env = self.env.remove(&id).unwrap_or_default();
        let (size, sizes) =
            tokio::sync::watch::channel(pty.as_ref().map_or((80, 24), |p| (p.cols, p.rows)));
        self.sizes.insert(id, size);
        let (folders, folder) = (self.host.folders.clone(), self.folder.clone());
        let terminal = match &run {
            super::exec::Run::Shell => Some(("shell", "shell".to_owned())),
            super::exec::Run::Agent(launcher) | super::exec::Run::SignIn(launcher) => {
                Some(("agent", launcher.clone()))
            }
            super::exec::Run::Command(_) => None,
        };
        let key = self
            .host
            .next
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some((kind, launcher)) = terminal {
            self.host.running.lock().unwrap().insert(
                key,
                Running {
                    session: uuid::Uuid::new_v4().to_string(),
                    folder_id: folder.clone(),
                    kind,
                    launcher,
                    tier: "folder",
                    started_at: chrono::Utc::now()
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                },
            );
        }
        let running = self.host.running.clone();
        tokio::spawn(async move {
            super::exec::bridge(execution, folders, folder, run, pty, env, sizes, channel).await;
            running.lock().unwrap().remove(&key);
        });
        Ok(())
    }
}
impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        offer: server::PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        // The offer names only the signature algorithm; a bare key is turned
        // away in `auth_publickey`, so only a certificate signs in.
        let _ = offer;
        Ok(if user == self.folder {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }
    async fn auth_publickey(
        &mut self,
        _: &str,
        _: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::reject())
    }
    async fn auth_openssh_certificate(
        &mut self,
        user: &str,
        certificate: &Certificate,
    ) -> Result<Auth, Self::Error> {
        if user != self.folder || !self.host.allows(&self.folder, None) {
            return Ok(Auth::reject());
        }
        let identity = &self.host.identity;
        let check = |refresh| {
            verify_certificate(
                certificate,
                &self.host.authorities.keys(refresh),
                &identity.device,
                &identity.account,
                Self::now(),
            )
        };
        let verdict = match check(false) {
            // A rotated authority: read the trusted keys again once.
            Err("Unknown certificate authority") => check(true),
            other => other,
        };
        Ok(match verdict {
            Ok(()) => Auth::Accept,
            Err(_) => Auth::reject(),
        })
    }
    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }
    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name == AGENT_SESSION_SUBSYSTEM {
            if !self.allows(Capability::Agent) {
                return session.channel_failure(id);
            }
            let Some(grant) = self
                .host
                .folders
                .resolve(&self.folder)
                .filter(|g| g.active && g.capabilities.contains(&Capability::Agent))
            else {
                return session.channel_failure(id);
            };
            if super::agent_session::is_home_directory(&grant.root)
                && (self.host.agent_bridge_dir.is_some()
                    || !self
                        .host
                        .folders
                        .is_personal_home(&self.folder, &grant.root))
            {
                return session.channel_failure(id);
            }
            let (host, folder) = (self.host.clone(), self.folder.clone());
            let allow: lines::Allow = {
                let (host, folder) = (host.clone(), folder.clone());
                Arc::new(move |capability| host.allows(&folder, Some(capability)))
            };
            if let Some(bridge_dir) = self.host.agent_bridge_dir.clone() {
                let Some(channel) = self.channels.remove(&id) else {
                    return session.channel_failure(id);
                };
                session.channel_success(id)?;
                let key = host.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
                host.channel_stops
                    .lock()
                    .unwrap()
                    .insert(key, (folder.clone(), Capability::Agent, stop_tx));
                let stops = host.channel_stops.clone();
                tokio::spawn(async move {
                    super::agent_session::forward_ssh_channel(
                        channel.into_stream(),
                        bridge_dir,
                        folder,
                        grant.root,
                        grant.capabilities,
                        allow,
                        stop_rx,
                    )
                    .await;
                    stops.lock().unwrap().remove(&key);
                });
                return Ok(());
            }
            let Some(service) = self.host.agent_sessions.clone() else {
                return session.channel_failure(id);
            };
            let Some(channel) = self.channels.remove(&id) else {
                return session.channel_failure(id);
            };
            session.channel_success(id)?;
            let resolve_root: super::agent_session::server::RootResolver = {
                let folders = host.folders.clone();
                Arc::new(move |fid| {
                    folders
                        .resolve(fid)
                        .filter(|g| {
                            g.active
                                && g.capabilities.contains(&Capability::Agent)
                                && (!super::agent_session::is_home_directory(&g.root)
                                    || folders.is_personal_home(fid, &g.root))
                        })
                        .map(|g| g.root)
                })
            };
            // Latch a withdrawal on this channel even if the folder is
            // shared again before an in-flight request finishes.
            let key = host.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (tx, stop) = tokio::sync::watch::channel(false);
            let stops = host.channel_stops.clone();
            stops
                .lock()
                .unwrap()
                .insert(key, (folder.clone(), Capability::Agent, tx));
            let revoked = stop.clone();
            let still_allowed: lines::Allow = Arc::new(move |cap| !*revoked.borrow() && allow(cap));
            tokio::spawn(async move {
                if still_allowed(Capability::Agent) {
                    super::agent_session::server::serve_until(
                        channel.into_stream(),
                        service,
                        folder,
                        resolve_root,
                        still_allowed,
                        stop,
                    )
                    .await;
                }
                stops.lock().unwrap().remove(&key);
            });
            return Ok(());
        }
        if name != FILES_SUBSYSTEM || !self.allows(Capability::Read) {
            return session.channel_failure(id);
        }
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let (host, folder) = (self.host.clone(), self.folder.clone());
        let allow: lines::Allow = {
            let (host, folder) = (host.clone(), folder.clone());
            Arc::new(move |capability| host.allows(&folder, Some(capability)))
        };
        tokio::spawn(lines::serve(
            channel.into_stream(),
            host.files.clone(),
            host.git.clone(),
            folder,
            allow,
        ));
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        id: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.ptys.insert(
            id,
            super::exec::Pty {
                term: term.chars().take(64).collect(),
                cols: cols.clamp(1, 1000) as u16,
                rows: rows.clamp(1, 1000) as u16,
            },
        );
        session.channel_success(id)
    }
    async fn env_request(
        &mut self,
        id: ChannelId,
        name: &str,
        value: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if safe_env(name) && value.len() < 256 {
            self.env
                .entry(id)
                .or_default()
                .push((name.to_owned(), value.to_owned()));
            session.channel_success(id)
        } else {
            session.channel_failure(id)
        }
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.start(id, super::exec::Run::Shell, Capability::Shell, session)
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let Ok(command) = std::str::from_utf8(data) else {
            return session.channel_failure(id);
        };
        if let Some(launcher) = command.strip_prefix(&format!("{AGENT_COMMAND} ")) {
            if launcher.ends_with(super::protocol::SIGN_IN_FLAG) {
                let Some(agent) = super::protocol::signing_in(launcher) else {
                    return session.channel_failure(id);
                };
                return self.start(
                    id,
                    super::exec::Run::SignIn(agent.to_owned()),
                    Capability::Agent,
                    session,
                );
            }
            let known = super::protocol::is_agent_launcher(launcher);
            if !known {
                return session.channel_failure(id);
            }
            return self.start(
                id,
                super::exec::Run::Agent(launcher.to_owned()),
                Capability::Agent,
                session,
            );
        }
        if command.is_empty() || command.len() > 64 * 1024 {
            return session.channel_failure(id);
        }
        self.start(
            id,
            super::exec::Run::Command(command.to_owned()),
            Capability::Shell,
            session,
        )
    }
    async fn x11_request(
        &mut self,
        id: ChannelId,
        _: bool,
        _: &str,
        _: &str,
        _: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(id)
    }
    async fn agent_request(&mut self, _: ChannelId, _: &mut Session) -> Result<bool, Self::Error> {
        Ok(false)
    }
    async fn window_change_request(
        &mut self,
        id: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(size) = self.sizes.get(&id) {
            let _ = size.send((cols.clamp(1, 1000) as u16, rows.clamp(1, 1000) as u16));
        }
        Ok(())
    }
}

/// The access side's check of the host: only the registered key.
struct Verifier {
    host_key: PublicKey,
}
impl russh::client::Handler for Verifier {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(match key {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => {
                key.key_data() == self.host_key.key_data()
            }
            _ => false,
        })
    }
}

/// One SSH connection to a folder on another computer.
pub struct Access {
    handle: russh::client::Handle<Verifier>,
    files: tokio::sync::Mutex<Option<FilesClient>>,
    agent_session: tokio::sync::Mutex<Option<RemoteAgentSessionClient>>,
}
impl Access {
    /// Logs in to `folder` over `stream` with `key` and the certificate the
    /// Cloud issued for it, checking the host against `host_key`.
    pub async fn connect<S>(
        stream: S,
        folder: &str,
        key: PrivateKey,
        certificate: &str,
        host_key: &str,
    ) -> Result<Self, HostError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let certificate = Certificate::from_openssh(certificate.trim())
            .map_err(|_| HostError::new("folder_unavailable"))?;
        let host_key = PublicKey::from_openssh(host_key.trim())
            .map_err(|_| HostError::new("folder_unavailable"))?;
        let config = Arc::new(russh::client::Config {
            // Two unanswered keepalives (about 20 s) end a dropped connection.
            keepalive_interval: Some(Duration::from_secs(10)),
            keepalive_max: 2,
            ..Default::default()
        });
        let mut handle = tokio::time::timeout(
            Duration::from_secs(20),
            russh::client::connect_stream(config, stream, Verifier { host_key }),
        )
        .await
        .map_err(|_| HostError::new("device_timeout"))?
        .map_err(|_| HostError::new("network_unavailable"))?;
        let auth = handle
            .authenticate_openssh_cert(folder, Arc::new(key), certificate)
            .await
            .map_err(|_| HostError::new("network_unavailable"))?;
        if !auth.success() {
            return Err(HostError::new("folder_unavailable"));
        }
        Ok(Self {
            handle,
            files: tokio::sync::Mutex::new(None),
            agent_session: tokio::sync::Mutex::new(None),
        })
    }
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }
    /// The folder's files channel, opened once and reused while open.
    pub async fn files(&self) -> Result<FilesClient, HostError> {
        let mut files = self.files.lock().await;
        if let Some(open) = files.as_ref().filter(|f| f.is_open()) {
            return Ok(open.clone());
        }
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| HostError::new("network_unavailable"))?;
        channel
            .request_subsystem(true, FILES_SUBSYSTEM)
            .await
            .map_err(|_| HostError::new("folder_unavailable"))?;
        confirmed(&mut channel)
            .await
            .map_err(|_| HostError::new("folder_unavailable"))?;
        let client = FilesClient::new(channel.into_stream());
        *files = Some(client.clone());
        Ok(client)
    }
    /// The folder's Channel 1 structured Agent session subsystem, opened once
    /// and reused while open over this same SSH connection.
    pub async fn agent_session(&self) -> Result<RemoteAgentSessionClient, HostError> {
        let mut slot = self.agent_session.lock().await;
        if let Some(open) = slot.as_ref().filter(|c| c.is_open()) {
            return Ok(open.clone());
        }
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| HostError::new("network_unavailable"))?;
        channel
            .request_subsystem(true, AGENT_SESSION_SUBSYSTEM)
            .await
            .map_err(|_| HostError::new("folder_unavailable"))?;
        confirmed(&mut channel)
            .await
            .map_err(|_| HostError::new("folder_unavailable"))?;
        let client = RemoteAgentSessionClient::new(channel.into_stream());
        *slot = Some(client.clone());
        Ok(client)
    }
    /// A terminal (`launcher` "shell") or an Agent, with a pty.
    pub async fn terminal(
        &self,
        launcher: &str,
        cols: u32,
        rows: u32,
    ) -> Result<Channel<russh::client::Msg>, HostError> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| HostError::new("network_unavailable"))?;
        channel
            .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|_| HostError::new("not_allowed"))?;
        confirmed(&mut channel).await?;
        let started = if launcher == "shell" {
            channel.request_shell(true).await
        } else {
            channel
                .exec(true, format!("{AGENT_COMMAND} {launcher}"))
                .await
        };
        started.map_err(|_| HostError::new("not_allowed"))?;
        confirmed(&mut channel).await?;
        Ok(channel)
    }
    /// One command, binary safe, with its exit status.
    pub async fn exec(&self, command: &str) -> Result<Channel<russh::client::Msg>, HostError> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|_| HostError::new("network_unavailable"))?;
        channel
            .exec(true, command)
            .await
            .map_err(|_| HostError::new("not_allowed"))?;
        confirmed(&mut channel).await?;
        Ok(channel)
    }
    pub async fn close(&self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "")
            .await;
    }
}

/// A terminal or an Agent running on the other computer, as its view
/// reads and drives it.
pub struct RemoteSession(Channel<russh::client::Msg>);
/// What a [`RemoteSession`] says next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    Exit(u32),
    Closed,
}
impl RemoteSession {
    pub async fn next(&mut self) -> Output {
        loop {
            match self.0.wait().await {
                Some(russh::ChannelMsg::Data { data })
                | Some(russh::ChannelMsg::ExtendedData { data, .. }) => {
                    return Output::Data(data.to_vec());
                }
                Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                    return Output::Exit(exit_status);
                }
                Some(russh::ChannelMsg::Close) | None => return Output::Closed,
                Some(_) => {}
            }
        }
    }
    pub async fn input(&self, bytes: &[u8]) {
        let _ = self.0.data(bytes).await;
    }
    pub async fn resize(&self, cols: u16, rows: u16) {
        let _ = self.0.window_change(cols.into(), rows.into(), 0, 0).await;
    }
    pub async fn close(&self) {
        let _ = self.0.close().await;
    }
}
impl Access {
    /// [`Access::terminal`] as a session for a view.
    pub async fn session(
        &self,
        launcher: &str,
        cols: u16,
        rows: u16,
    ) -> Result<RemoteSession, HostError> {
        self.terminal(launcher, cols.into(), rows.into())
            .await
            .map(RemoteSession)
    }
}

/// Waits for the host's answer to the request just sent on `channel`.
async fn confirmed(channel: &mut Channel<russh::client::Msg>) -> Result<(), HostError> {
    loop {
        match channel.wait().await {
            Some(russh::ChannelMsg::Success) => return Ok(()),
            Some(russh::ChannelMsg::Failure) | Some(russh::ChannelMsg::Close) | None => {
                return Err(HostError::new("not_allowed"));
            }
            Some(_) => {}
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/ssh.rs"]
mod integration_tests;
