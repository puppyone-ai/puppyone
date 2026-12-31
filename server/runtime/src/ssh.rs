//! SSH that ends on the Server (`transport.ssh`, `host-ssh-server.mjs`,
//! `host-ssh-client.mjs`). The Cloud admits a tunnel for one folder and
//! relays its bytes; everything else is decided at the two ends.
//!
//! The Server: its identity is this device's registered Ed25519 key; a
//! client logs in only with an Ed25519 user certificate from the Cloud's SSH
//! authority, for this device (principal), for this computer's account (key
//! id `user:<account>` or a folder-bound `read-v1` / `exec-v1` scope), valid now, with no critical options. The SSH user
//! is the folder, which must be the folder the tunnel was admitted for and
//! still shared here. It serves the `puppyone-files` subsystem, and shell,
//! pty and exec when an execution service is present; no forwarding of any
//! kind, no X11, no agent, no SFTP. Every request reads this computer's
//! consent again.
//!
use super::{
    CapabilityCheck,
    agent_session::Channel1Handler,
    files::{FilesServer, Folders},
    process_channel::{Execution, Run, RunGrant},
    protocol::{AGENT_COMMAND, AGENT_SESSION_SUBSYSTEM, Capability, FILES_SUBSYSTEM},
};
use russh::{
    Channel, ChannelId,
    keys::{
        Certificate, PrivateKey, PublicKey,
        ssh_key::{self, certificate::CertType},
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

mod agent_service;
mod apps;
mod authorization;
use authorization::Authority;
mod computer_execution;
mod computer_service;

/// The scope comes exclusively from the CA-signed key ID. Unknown or consumed
/// scopes have no authority, even if the folder grants the owner every service.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Desktop,
    Apps { expires: u64 },
    ExecuteInFolder { expires: u64 },
    ExecuteOnComputer { expires: u64 },
    Read { expires: u64 },
}

/// At most this many SSH connections at once on a Server.
const MAX_CONNECTIONS: usize = 16;
/// Environment a client may set.
fn safe_env(name: &str) -> bool {
    matches!(name, "TERM" | "LANG" | "COLORTERM")
        || name
            .strip_prefix("LC_")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase()))
}

pub use po_transport::ssh::{new_key, public_line};

/// `verifyUserCertificate`: a certificate the Server accepts for `device`
/// and `account` at `now` (Unix seconds).
pub fn verify_certificate(
    certificate: &Certificate,
    authorities: &[PublicKey],
    device: &str,
    account: &str,
    now: u64,
) -> Result<(), &'static str> {
    certificate_scope(certificate, authorities, device, account, None, now).map(|_| ())
}

fn certificate_scope(
    certificate: &Certificate,
    authorities: &[PublicKey],
    device: &str,
    account: &str,
    folder: Option<&str>,
    now: u64,
) -> Result<Scope, &'static str> {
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
    if !certificate.critical_options().is_empty() {
        return Err("certificate carries critical options");
    }
    if certificate.key_id() == format!("user:{account}") {
        return Ok(Scope::Desktop);
    }
    if folder.is_some_and(|id| certificate.key_id() == format!("apps-v1:{account}:{id}")) {
        return Ok(Scope::Apps {
            expires: certificate.valid_before(),
        });
    }
    if folder.is_some_and(|id| certificate.key_id() == format!("device-exec-v1:{account}:{id}")) {
        return Ok(Scope::ExecuteOnComputer {
            expires: certificate.valid_before(),
        });
    }
    if folder.is_some_and(|id| certificate.key_id() == format!("exec-v1:{account}:{id}")) {
        return Ok(Scope::ExecuteInFolder {
            expires: certificate.valid_before(),
        });
    }
    if folder.is_some_and(|id| certificate.key_id() == format!("read-v1:{account}:{id}")) {
        return Ok(Scope::Read {
            expires: certificate.valid_before(),
        });
    }
    Err("certificate is for another account or folder")
}

/// Who this Server is: its account, its device id and its device key.
pub struct ServerIdentity {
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
/// Only personal ServerConnections install this replay guard. Its lifetime is the Server
/// listener's, shared by all its SSH connections. Never evict live keys.
#[derive(Default)]
struct RestrictedKeys(Mutex<HashMap<ssh_key::Fingerprint, u64>>);

impl RestrictedKeys {
    fn claim(&self, certificate: &Certificate, now: u64) -> bool {
        let key = certificate
            .public_key()
            .fingerprint(ssh_key::HashAlg::Sha256);
        let mut keys = self.0.lock().unwrap();
        keys.retain(|_, expires| *expires > now);
        if keys.len() >= 4096 || keys.contains_key(&key) {
            return false;
        }
        keys.insert(key, certificate.valid_before());
        true
    }
}

/// The Server's SSH endpoint.
#[derive(Clone)]
pub struct ServerSsh {
    pub identity: Arc<ServerIdentity>,
    pub authorities: Arc<dyn Authorities>,
    pub folders: Arc<dyn Folders>,
    pub files: Option<Arc<dyn FilesServer>>,
    pub(crate) file_activity: Option<crate::files::channel::FileActivity>,
    pub execution: Option<Arc<dyn Execution>>,
    /// The folders' Git, where this computer can run it.
    pub git: Option<Arc<dyn super::git::GitServer>>,
    /// Local state directory holding the Window process's Channel 1 bridge
    /// socket (`agent-bridge.sock`) in Phase 1. Takes precedence over
    /// `agent_sessions` when set so Server never starts a second Agent runtime.
    pub agent_bridge_dir: Option<PathBuf>,
    /// Channel 1 structured Agent session daemon (`puppyone-agent-session`)
    /// used in tests and Phase 3.
    pub agent_sessions: Option<Arc<dyn Channel1Handler>>,
    pub(crate) apps: Option<Arc<dyn po_server_ports::apps::Apps>>,
    apps_endpoint: bool,
    device_endpoint: bool,
    device_execution: Option<Arc<dyn Execution>>,
    pub(super) device_grant: tokio::sync::watch::Sender<Option<String>>,
    restricted_keys: Option<Arc<RestrictedKeys>>,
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
impl ServerSsh {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new(
        identity: Arc<ServerIdentity>,
        authorities: Arc<dyn Authorities>,
        folders: Arc<dyn Folders>,
        execution: Option<Arc<dyn Execution>>,
    ) -> Self {
        Self::with_modules(identity, authorities, folders, execution, Some(po_server_files::module()))
    }

    pub fn with_modules(
        identity: Arc<ServerIdentity>,
        authorities: Arc<dyn Authorities>,
        folders: Arc<dyn Folders>,
        execution: Option<Arc<dyn Execution>>,
        files: Option<po_server_ports::files::FilesModule>,
    ) -> Self {
        Self {
            file_activity: None,
            files: files.map(|module| (module.open)(folders.clone())),
            identity,
            authorities,
            folders,
            execution,
            git: None,
            agent_bridge_dir: None,
            agent_sessions: None,
            apps: None,
            apps_endpoint: false,
            device_endpoint: false,
            device_execution: None,
            device_grant: tokio::sync::watch::Sender::new(None),
            restricted_keys: None,
            connections: Arc::default(),
            channel_stops: Arc::default(),
            running: Arc::default(),
            next: Arc::default(),
        }
    }
    pub(super) fn enable_computer_cli(
        &mut self,
        execution: Option<Arc<dyn Execution>>,
    ) {
        self.device_execution = execution;
        self.restricted_keys = Some(Arc::default());
    }

    pub(super) fn shared(&self, folder: &str) -> bool {
        if self.apps_endpoint {
            return self.apps.is_some();
        }
        self.folders
            .resolve(folder)
            .is_some_and(|g| g.allows(Capability::Read))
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
        let access = self
            .folders
            .resolve(folder)
            .filter(|g| g.active)
            .map(|g| super::access::FolderAccess::from_grants(&g.capabilities))
            .unwrap_or_default();
        for (open, cap, stop) in self.channel_stops.lock().unwrap().values() {
            if open == folder && !access.allows(*cap) {
                let _ = stop.send(true);
            }
        }
        if !access.allows(Capability::Agent)
            && let Some(endpoint) = &self.agent_sessions
        {
            endpoint.revoke_remote(Some(folder), None);
        }
        if access.read {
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
    pub(super) fn shutdown(&self) {
        self.device_grant.send_replace(None);
        self.close_all();
    }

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
            || !self.shared(&folder)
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
            authority: None,
            server: self.clone(),
            folder,
            channels: HashMap::new(),
            ptys: HashMap::new(),
            env: HashMap::new(),
            sizes: HashMap::new(),
        };
        let served = match server::run_stream(config, stream, handler).await {
            Ok(mut session) => {
                // Dropping RunningSession detaches its worker. Explicitly
                // disconnect so revocation also reaches the peer and children.
                tokio::select! {
                    _ = &mut session => {}
                    _ = stopped.changed() => {
                        let _ = session.handle().disconnect(
                            russh::Disconnect::ByApplication, "Sharing stopped".into(), String::new()
                        ).await;
                    }
                }
                true
            }
            Err(_) => false,
        };
        self.connections.lock().unwrap().remove(&id);
        served
    }
}

/// One SSH connection to the Server.
struct Connection {
    authority: Option<Authority>,
    server: ServerSsh,
    folder: String,
    channels: HashMap<ChannelId, Channel<Msg>>,
    ptys: HashMap<ChannelId, super::process_channel::Pty>,
    env: HashMap<ChannelId, Vec<(String, String)>>,
    /// The size of each running terminal, which a window change updates.
    sizes: HashMap<ChannelId, tokio::sync::watch::Sender<(u16, u16)>>,
}
impl Connection {
    fn desktop(&self) -> bool {
        self.authority.as_ref().is_some_and(Authority::desktop)
    }

    fn authorize(&self, action: Capability) -> Option<super::files::Grant> {
        self.authority
            .as_ref()?
            .authorize(&self.server, &self.folder, action)
    }

    fn permission_check(&self) -> CapabilityCheck {
        let (authority, server, folder) = (
            self.authority.clone(),
            self.server.clone(),
            self.folder.clone(),
        );
        Arc::new(move |action| {
            authority
                .as_ref()
                .and_then(|a| a.authorize(&server, &folder, action))
                .is_some()
        })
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
        run: Run,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let pty = self.ptys.get(&id).cloned();
        let ordinary = matches!(run, Run::Command(_));
        // Interactive and provider sessions are Desktop-only. The authority
        // below checks the actual action and expiry for ordinary commands.
        let permitted = if self.desktop() {
            ordinary || pty.is_some()
        } else {
            ordinary && pty.is_none()
        };
        let allowed = permitted && self.authorize(run.capability()).is_some();
        let Some(execution) = self.server.execution.clone().filter(|_| allowed) else {
            return session.channel_failure(id);
        };
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        let run = if self.desktop() {
            run
        } else {
            self.authority = None; // Spend this connection before dispatch, including on spawn failure.
            let Run::Command(command) = run else {
                return session.channel_failure(id);
            };
            Run::Scoped(command)
        };
        session.channel_success(id)?;
        let env = self.env.remove(&id).unwrap_or_default();
        let (size, sizes) =
            tokio::sync::watch::channel(pty.as_ref().map_or((80, 24), |p| (p.cols, p.rows)));
        self.sizes.insert(id, size);
        let (folders, folder) = (self.server.folders.clone(), self.folder.clone());
        let terminal = match &run {
            Run::Shell => Some(("shell", "shell".to_owned())),
            Run::Agent(launcher) | Run::SignIn(launcher) => {
                Some(("agent", launcher.clone()))
            }
            Run::Command(_) | Run::Scoped(_) => None,
        };
        let key = self
            .server
            .next
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some((kind, launcher)) = terminal {
            self.server.running.lock().unwrap().insert(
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
        let running = self.server.running.clone();
        let stops = self.server.channel_stops.clone();
        let (stop, revoked) = tokio::sync::watch::channel(false);
        stops
            .lock()
            .unwrap()
            .insert(key, (folder.clone(), run.capability(), stop));
        tokio::spawn(async move {
            super::process_channel::bridge(
                execution, folders, folder, run, pty, env, sizes, channel, revoked,
            )
            .await;
            stops.lock().unwrap().remove(&key);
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
        if user != self.folder || !self.server.shared(&self.folder) {
            return Ok(Auth::reject());
        }
        let identity = &self.server.identity;
        let check = |refresh| {
            certificate_scope(
                certificate,
                &self.server.authorities.keys(refresh),
                &identity.device,
                &identity.account,
                Some(&self.folder),
                Self::now(),
            )
        };
        let verdict = match check(false) {
            // A rotated authority: read the trusted keys again once.
            Err("Unknown certificate authority") => check(true),
            other => other,
        };
        Ok(match verdict {
            Ok(scope)
                if matches!(scope, Scope::ExecuteOnComputer { .. })
                    != self.server.device_endpoint
                    || matches!(scope, Scope::Apps { .. }) != self.server.apps_endpoint =>
            {
                Auth::reject()
            }
            Ok(
                Scope::ExecuteOnComputer { .. }
                | Scope::ExecuteInFolder { .. }
                | Scope::Apps { .. }
                | Scope::Read { .. },
            ) if !self
                .server
                .restricted_keys
                .as_ref()
                .is_some_and(|keys| keys.claim(certificate, Self::now())) =>
            {
                Auth::reject()
            }
            Ok(scope) => {
                self.authority = Some(Authority::verified(identity, &self.folder, scope));
                Auth::Accept
            }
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
        match name {
            AGENT_SESSION_SUBSYSTEM if self.desktop() => self.agent_session(id, session),
            po_contracts::apps::SUBSYSTEM
            | po_contracts::apps::HEADLESS
            | po_contracts::apps::CHAT => self.apps(id, session, name),
            FILES_SUBSYSTEM => self.files(id, session),
            _ => session.channel_failure(id),
        }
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
        if !self.desktop() {
            return session.channel_failure(id);
        }
        self.ptys.insert(
            id,
            super::process_channel::Pty {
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
        if self.desktop() && safe_env(name) && value.len() < 256 {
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
        self.start(id, Run::Shell, session)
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
            if !self.desktop() {
                return session.channel_failure(id);
            }
            return self.launch_agent(id, launcher, session);
        }
        self.exec_command(id, command, session)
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

#[cfg(test)]
#[path = "../../../tests/regression/server/integration/po_server_runtime/ssh.rs"]
mod integration_tests;
