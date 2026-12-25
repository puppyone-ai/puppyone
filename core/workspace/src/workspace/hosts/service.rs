//! PuppyOne Host (`host-service/service.mjs`): what serves this computer's
//! shared folders to the owner's other computers. It owns the device key,
//! the folder registry (folder ID → local root, kept only here), the file
//! service, remote execution and the outbound device connection, and keeps
//! sharing after the App quits. The App lends it the signed-in person only
//! for the Cloud calls that need one ([`Person`]); that credential never
//! enters the host.
use super::{
    access::FolderAccess,
    connector::{Connector, Gateway, HttpGateway, Status as Connection},
    exec::{FolderSandbox, Mechanism},
    identity::{DeviceIdentity, KeyStore, Owner},
    registry::{Execution, Registry, Shared},
    remote::runtime,
    ssh::{Authorities, HostIdentity, HostSsh},
};
use russh::keys::PublicKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// What the Cloud answered a cloud computer's enrollment: the device it is
/// now, whose, and the folder it shares.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Enrolled {
    #[serde(rename = "owner_user_id")]
    pub account_id: String,
    pub device_id: String,
    pub folder_id: String,
}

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
/// What the host asks of the App for the signed-in person.
pub trait Person: Send + Sync {
    fn session(&self) -> Option<PersonSession>;
    /// One host route (`isHostServiceRoute`), as that person.
    fn api(&self, method: &str, route: &str, body: Option<Value>) -> Result<Value, String>;
    /// The desktop checks a fresh owner catalog without lending the Host a
    /// credential or exposing the other computers in the catalog.
    fn verify_recovery(
        &self,
        _expected: &PersonSession,
        _device: Option<&str>,
    ) -> Result<bool, String> {
        Err("Sign in again to reconnect this computer.".to_owned())
    }
    /// Registration must be scoped to the session that owns the key.
    fn register_device(&self, expected: &PersonSession, body: Value) -> Result<Value, String> {
        if self.session().as_ref() != Some(expected) {
            return Err("The sign-in changed.".into());
        }
        self.api("POST", "/hosts/devices", Some(body))
    }
    /// A short-lived model token for this computer's Host, issued to the
    /// person (`POST /ai/model-tokens`, `{token, expires_at}`): the Host
    /// spends PuppyOne compute with it and never holds their credential.
    /// Refused unless `user_id` is still the one signed in.
    fn model_token(&self, user_id: &str) -> Result<Value, String> {
        let _ = user_id;
        Err("PuppyOne compute is not available to this computer's Host.".into())
    }
}
/// `process.platform`, as the Cloud names it.
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        _ => "linux",
    }
}
/// `HOST_ROUTE`: the only routes the host may ask the App to call.
pub fn is_host_route(route: &str) -> bool {
    let Some(rest) = route.strip_prefix("/hosts/devices") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').skip(1).collect();
    let id = |s: &str| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    match parts.as_slice() {
        [] => rest.is_empty(),
        [device] => id(device),
        [device, "folders"] => id(device),
        [device, "folders", folder] => id(device) && id(folder),
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Sharing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen: Option<super::screen::Grant>,
    // Owned by the exact account + registration in active. Never inferred from Home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_exec: Option<(Owner, String)>,
    deployment: Option<String>,
    #[serde(default)]
    paused: bool,
    active: Option<Owner>,
}

/// The Cloud's SSH certificate authority: public, fetched, refreshed when
/// a certificate names one this host has not seen.
struct CachedAuthorities {
    gateway: Arc<dyn Gateway>,
    keys: Mutex<Vec<PublicKey>>,
}
impl CachedAuthorities {
    async fn fetch(&self) -> bool {
        let Ok(lines) = self.gateway.authorities().await else {
            return false;
        };
        let keys: Vec<PublicKey> = lines
            .iter()
            .filter_map(|l| PublicKey::from_openssh(l.trim()).ok())
            .collect();
        let found = !keys.is_empty();
        if found {
            *self.keys.lock().unwrap() = keys;
        }
        found
    }
}
impl Authorities for CachedAuthorities {
    fn keys(&self, refresh: bool) -> Vec<PublicKey> {
        if refresh || self.keys.lock().unwrap().is_empty() {
            let fetch = self.fetch();
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    tokio::task::block_in_place(|| handle.block_on(fetch));
                }
                Err(_) => {
                    runtime().block_on(fetch);
                }
            }
        }
        self.keys.lock().unwrap().clone()
    }
}

struct Services {
    deployment: String,
    identity: Arc<DeviceIdentity>,
    registry: Arc<Registry>,
    // A presence lease remains available when home registration is unavailable.
    home_pending: std::sync::atomic::AtomicBool,
    // Unlike active sharing, this is not resumed by the daemon on its own.
    presence: Mutex<Option<Owner>>,
    // Bound to the exact current registration, never to a hostname.
    previous: Mutex<Option<(Owner, Owner)>>,
    recovery: Mutex<Option<super::identity::Recovery>>,
    owner: Arc<Mutex<Option<Owner>>>,
    connector: Connector,
    authorities: Arc<CachedAuthorities>,
    ssh: Mutex<Option<HostSsh>>,
}

pub type Notify = Arc<dyn Fn(&str, Value) + Send + Sync>;
/// Control-channel methods the Host process adds beside the host's own
/// (`modelConnectionsChanged`, `sessionStatuses`): `None` for a method it
/// does not answer.
pub type ProcessMethods = Arc<dyn Fn(&str, &Value) -> Option<Result<Value, String>> + Send + Sync>;
/// What the host answers about sharing where this build does not offer it.
pub const SHARING_UNAVAILABLE: &str = "Other computers is unavailable in this build.";
pub type Gateways = Arc<dyn Fn(&str) -> Arc<dyn Gateway> + Send + Sync>;
pub type Keys = Arc<dyn Fn() -> Box<dyn KeyStore> + Send + Sync>;

pub struct HostService {
    dir: PathBuf,
    keys: Keys,
    gateways: Gateways,
    person: Mutex<Option<Arc<dyn Person>>>,
    sharing: Mutex<Option<Sharing>>,
    services: Mutex<Option<Arc<Services>>>,
    sandbox: Option<Arc<FolderSandbox>>,
    git: Option<Arc<super::git::GitService>>,
    supported: FolderAccess,
    authority: super::access::AgentAuthority,
    modules: super::process::HostModules,
    personal_home: Option<PathBuf>,
    channel1: Mutex<Option<Arc<dyn super::agent_session::Channel1Handler>>>,
    app_version: String,
    machine_id: Option<uuid::Uuid>,
    instance_id: uuid::Uuid,
    /// `status` and `revoked`, for whoever watches the host.
    notify: Mutex<Option<Notify>>,
    serial: Mutex<()>,
    /// Whether this build shares folders with other computers (the release
    /// gate): without it the Host still runs this computer's Agents.
    sharing_available: std::sync::atomic::AtomicBool,
    methods: Mutex<Option<ProcessMethods>>,
}

/// The search path a login shell would have, for Agents' launchers.
fn search_path() -> String {
    crate::platform::environment::search_path()
        .to_string_lossy()
        .into_owned()
}

impl HostService {
    /// The host for `dir` (its state), with `app_data` hidden from the folder
    /// tier. `gateways` and `keys` are the real ones outside tests.
    pub fn new(
        dir: PathBuf,
        app_data: Vec<PathBuf>,
        app_version: &str,
        gateways: Option<Gateways>,
        keys: Keys,
        sandbox: Option<Mechanism>,
    ) -> Arc<Self> {
        let supported = FolderAccess::personal(true, sandbox.is_some());
        Self::with_access(
            dir,
            app_data,
            app_version,
            gateways,
            keys,
            sandbox,
            supported,
            super::access::AgentAuthority::Guest,
            Default::default(),
        )
    }

    /// Register a cloud device before the chat store is available. Keep the
    /// same module selection for the initial share and the serving Host.
    pub fn for_enrollment(
        dir: PathBuf,
        app_version: &str,
        options: &super::process::HostProcessOptions,
    ) -> Arc<Self> {
        Self::with_access(
            dir,
            vec![],
            app_version,
            options.gateways.clone(),
            options.keys.clone(),
            None,
            options
                .modules
                .folder_access(options.agent_authority, false, false),
            options.agent_authority,
            options.modules.clone(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_access(
        dir: PathBuf,
        app_data: Vec<PathBuf>,
        app_version: &str,
        gateways: Option<Gateways>,
        keys: Keys,
        sandbox: Option<Mechanism>,
        supported: FolderAccess,
        authority: super::access::AgentAuthority,
        modules: super::process::HostModules,
    ) -> Arc<Self> {
        let sandbox = sandbox.map(|mechanism| {
            Arc::new(FolderSandbox::with_mechanism(
                Some(mechanism),
                crate::platform::paths::home_dir(),
                app_data,
                search_path(),
            ))
        });
        let git = modules
            .git
            .zip(sandbox.clone())
            .and_then(|(create, sandbox)| create(sandbox));
        let mut supported = supported;
        if modules.git.is_some() && git.is_none() {
            supported.execution.git = false;
        }
        let machine_id = (authority == super::access::AgentAuthority::PersonalOwner)
            .then(|| {
                let root = dir
                    .parent()
                    .filter(|p| super::process::state_dir(p) == dir)
                    .unwrap_or(&dir);
                crate::platform::paths::local_machine_id(root).ok()
            })
            .flatten();
        Arc::new(Self {
            machine_id,
            dir,
            keys,
            gateways: gateways.unwrap_or_else(|| {
                Arc::new(|deployment: &str| {
                    Arc::new(HttpGateway::new(deployment)) as Arc<dyn Gateway>
                })
            }),
            person: Mutex::new(None),
            instance_id: uuid::Uuid::new_v4(),
            sharing: Mutex::new(None),
            services: Mutex::new(None),
            sandbox,
            git,
            supported,
            authority,
            modules,
            personal_home: (authority == super::access::AgentAuthority::PersonalOwner
                && supported.allows(super::protocol::Capability::Agent)
                && !crate::platform::paths::isolated_host()
                && !cfg!(test))
            .then(crate::platform::paths::home_dir),
            channel1: Mutex::new(None),
            app_version: app_version.to_owned(),
            notify: Mutex::new(None),
            serial: Mutex::new(()),
            sharing_available: std::sync::atomic::AtomicBool::new(true),
            methods: Mutex::new(None),
        })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn disable_fixture_home(&mut self) {
        // A test binary can link this crate without cfg(test). Never offer
        // the developer's real home as an implicit grant to a fixture.
        self.personal_home = None;
    }

    /// Attaches a host-side Channel 1 [`super::agent_session::Channel1Handler`]
    /// supplied by the composition root (e.g. `po-agent`'s `AgentHostHandle`).
    pub fn set_channel1(&self, executor: Arc<dyn super::agent_session::Channel1Handler>) {
        *self.channel1.lock().unwrap() = Some(executor);
    }
    pub fn set_notify(&self, notify: Notify) {
        *self.notify.lock().unwrap() = Some(notify);
    }
    /// The App connected (or left): the person it lends, if any.
    pub fn set_person(&self, person: Option<Arc<dyn Person>>) {
        *self.person.lock().unwrap() = person;
    }
    /// Whether this build shares folders (`false`: the release gate is
    /// closed). Without it the host never connects to the Cloud as a device
    /// and refuses every sharing method; it still answers `status`, pausing
    /// and stopping what an earlier build left running.
    pub fn set_sharing_available(&self, available: bool) {
        self.sharing_available
            .store(available, std::sync::atomic::Ordering::SeqCst);
    }
    pub fn sharing_available(&self) -> bool {
        self.sharing_available
            .load(std::sync::atomic::Ordering::SeqCst)
    }
    /// Adds the Host process's own control-channel methods.
    pub fn add_methods(&self, methods: ProcessMethods) {
        *self.methods.lock().unwrap() = Some(methods);
    }
    /// Tells every connected App `event` (the Host process's own events).
    pub fn publish(&self, event: &str, data: Value) {
        self.emit(event, data);
    }
    fn emit(&self, event: &str, data: Value) {
        let notify = self.notify.lock().unwrap().clone();
        if let Some(notify) = notify {
            notify(event, data);
        }
    }
    fn sharing_file(&self) -> PathBuf {
        self.dir.join("host-sharing.json")
    }
    /// The Cloud deployment and the device this Host serves as, from the
    /// state in `dir`, when it is sharing (a provisioned cloud computer
    /// always is).
    pub fn active_device(dir: &Path) -> Option<(String, Owner)> {
        let sharing: Sharing = std::fs::read(dir.join("host-sharing.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())?;
        if sharing.paused {
            return None;
        }
        Some((sharing.deployment?, sharing.active?))
    }
    /// True once this computer has shared something.
    pub fn has_state(dir: &Path) -> bool {
        dir.join("host-sharing.json").exists()
    }
    /// Only a cloud computer's owner signs an Agent in without a sandbox.
    fn owner_sign_in(&self) -> Option<Arc<dyn super::exec::Execution>> {
        (self.authority == super::access::AgentAuthority::CloudOwner).then(|| {
            Arc::new(super::exec::OwnerSignIn {
                search_dirs: crate::platform::environment::search_dirs(),
            }) as _
        })
    }
    fn sharing(&self) -> Sharing {
        let mut sharing = self.sharing.lock().unwrap();
        sharing
            .get_or_insert_with(|| {
                std::fs::read(self.sharing_file())
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default()
            })
            .clone()
    }
    fn save(&self, change: impl FnOnce(&mut Sharing)) -> Result<Sharing, String> {
        let mut current = self.sharing();
        change(&mut current);
        super::identity::save_private(
            &self.sharing_file(),
            &serde_json::to_vec(&current).map_err(|e| e.to_string())?,
        )?;
        *self.sharing.lock().unwrap() = Some(current.clone());
        Ok(current)
    }
    /// The App's signed-in person this Host borrows, while an App is connected.
    pub fn signed_in(&self) -> Option<Arc<dyn Person>> {
        self.person.lock().unwrap().clone()
    }
    fn person(&self) -> Result<Arc<dyn Person>, String> {
        self.person
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "Open PuppyOne and sign in to change what this computer shares.".into())
    }
    /// The signed-in person on this host's deployment.
    fn session(&self, services: &Services) -> Result<(Arc<dyn Person>, PersonSession), String> {
        let person = self.person()?;
        let session = person
            .session()
            .filter(|s| s.api_base_url.trim_end_matches('/') == services.deployment)
            .ok_or("Sign in to the current Cloud deployment first.")?;
        Ok((person, session))
    }
    fn services(&self) -> Result<Arc<Services>, String> {
        self.services
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "PuppyOne Host is not configured for a Cloud deployment.".into())
    }
    fn build(self: &Arc<Self>, deployment: &str) -> Arc<Services> {
        let gateway = (self.gateways)(deployment);
        let identity = Arc::new(
            if self.authority == super::access::AgentAuthority::PersonalOwner {
                DeviceIdentity::personal(&self.dir, (self.keys)(), deployment)
            } else {
                DeviceIdentity::new(
                    self.dir.join("host-device-identity.json"),
                    (self.keys)(),
                    deployment,
                )
            },
        );
        let mut registry = Registry::new(self.dir.join("host-folder-registry.json"), deployment);
        if let Some(home) = &self.personal_home {
            registry = registry.with_home(home);
        }
        let registry = Arc::new(registry);
        let (status, revoked) = (Arc::downgrade(self), Arc::downgrade(self));
        let screen = Arc::downgrade(self);
        let screen_deployment = deployment.to_owned();
        let connector = Connector::new(
            gateway.clone(),
            identity.clone(),
            registry.clone(),
            &self.app_version,
            move |_| {
                if let Some(host) = status.upgrade() {
                    host.emit("status", host.status_value(false));
                }
            },
            move |owner| {
                if let Some(host) = revoked.upgrade() {
                    host.forget_revoked(owner);
                }
            },
        )
        .with_screen(Arc::new(move |owner| {
            let host = screen.upgrade()?;
            let state = host.sharing();
            state.screen.filter(|g| {
                g.owner == *owner
                    && !state.paused
                    && host.screen_available()
                    && state.deployment.as_deref() == Some(screen_deployment.as_str())
            })
        }))
        .with_instance(self.instance_id);
        Arc::new(Services {
            deployment: deployment.to_owned(),
            identity,
            registry,
            home_pending: Default::default(),
            presence: Mutex::default(),
            previous: Mutex::default(),
            recovery: Mutex::default(),
            owner: Arc::default(),
            connector,
            authorities: Arc::new(CachedAuthorities {
                gateway,
                keys: Mutex::default(),
            }),
            ssh: Mutex::new(None),
        })
    }
    /// Deny locally first, then drop the key: a later share registers anew.
    fn forget_revoked(&self, owner: &Owner) {
        let _serial = self.serial.lock().unwrap();
        let Ok(services) = self.services() else {
            return;
        };
        self.retire_registration(&services, owner);
    }

    fn retire_registration(&self, services: &Services, owner: &Owner) {
        let active = self.sharing().active.as_ref() == Some(owner);
        let announced = services.presence.lock().unwrap().as_ref() == Some(owner);
        if active || announced {
            self.disconnect(services);
        }
        if active
            || self
                .sharing()
                .screen
                .as_ref()
                .is_some_and(|grant| &grant.owner == owner)
        {
            let _ = self.save(|s| {
                if active {
                    s.device_exec = None;
                    s.active = None
                }
                if s.screen.as_ref().is_some_and(|grant| &grant.owner == owner) {
                    s.screen = None
                }
            });
        }
        let roots = services.registry.forget_device(owner);
        services.identity.forget(owner);
        if active || announced {
            services
                .home_pending
                .store(false, std::sync::atomic::Ordering::Release);
            *services.recovery.lock().unwrap() =
                services.identity.recovery(&owner.account_id).ok().flatten();
            *services.previous.lock().unwrap() = None;
        }
        self.emit(
            "revoked",
            json!({"accountId": owner.account_id, "deviceId": owner.device_id, "roots": roots}),
        );
        self.emit("status", self.status_value(false));
    }
    fn connect_active(&self, services: &Services) {
        let sharing = self.sharing();
        if sharing.paused || services.connector.is_active() {
            return;
        }
        let Some(owner) = sharing.active.filter(|o| {
            (self.supported.read && services.registry.has_active(o))
                || sharing
                    .device_exec
                    .as_ref()
                    .is_some_and(|(who, _)| who == o && self.device_exec_available())
        }) else {
            let presence = services.presence.lock().unwrap().clone();
            if let Some(owner) = presence {
                services.connector.announce(owner);
            }
            return;
        };
        let Ok(key) = services.identity.key(&owner) else {
            return;
        };
        // The first certificate need not wait for the authority's keys.
        let authorities = services.authorities.clone();
        runtime().spawn(async move {
            authorities.fetch().await;
        });
        *services.owner.lock().unwrap() = Some(owner.clone());
        let mut ssh = HostSsh::new(
            Arc::new(HostIdentity {
                account: owner.account_id.clone(),
                device: owner.device_id.clone(),
                key,
            }),
            services.authorities.clone(),
            Arc::new(Shared {
                supported: self.supported,
                registry: services.registry.clone(),
                owner: services.owner.clone(),
            }),
            self.modules
                .terminal
                .zip(self.sandbox.clone())
                .map(|(create, sandbox)| create(sandbox))
                .or_else(|| self.owner_sign_in()),
        );
        if self.authority == super::access::AgentAuthority::PersonalOwner {
            ssh.enable_computer_cli(self.modules.execute.clone());
            if let Some((who, id)) = sharing.device_exec
                && who == owner
                && self.device_exec_available()
            {
                ssh.set_device_grant(Some(id));
            }
        }
        ssh.git = self.git.clone();
        if let Some(endpoint) = self.channel1.lock().unwrap().clone() {
            ssh.agent_sessions = Some(endpoint);
        } else if self.modules.agent_runtime {
            // Phase 1: Host forwards Channel 1 (`puppyone-agent-session`) to
            // the running Window process over the local agent bridge socket
            // instead of starting a second Agent runtime.
            ssh.agent_bridge_dir = Some(self.dir.clone());
        }
        *services.ssh.lock().unwrap() = Some(ssh.clone());
        services.connector.connect(owner, ssh);
    }
    fn enforce(&self, services: &Services, folder: &str) {
        if let Some(ssh) = services.ssh.lock().unwrap().as_ref() {
            ssh.enforce(folder);
        }
    }

    // ------------------------------------------------------------ methods
    /// On launch: resume sharing if it was sharing and not paused.
    pub fn start(self: &Arc<Self>) {
        if !self.sharing_available() {
            return;
        }
        let _serial = self.serial.lock().unwrap();
        if let Some(deployment) = self.sharing().deployment {
            let services = self.build(&deployment);
            *self.services.lock().unwrap() = Some(services.clone());
            self.connect_active(&services);
        }
    }
    /// The App tells the host which Cloud it belongs to; another deployment
    /// never inherits the previous one's sharing.
    pub fn configure(self: &Arc<Self>, api: &str) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let deployment = api.trim_end_matches('/').to_owned();
        let current = self.services.lock().unwrap().clone();
        if current.as_ref().map(|s| &s.deployment) != Some(&deployment) {
            if let Some(previous) = current {
                previous.connector.stop();
                if let Some(ssh) = previous.ssh.lock().unwrap().take() {
                    ssh.shutdown();
                }
            }
            if self.sharing().deployment.as_ref() != Some(&deployment) {
                self.save(|s| {
                    s.deployment = Some(deployment.clone());
                    s.screen = None;
                    s.device_exec = None;
                    s.active = None;
                })?;
            }
            *self.services.lock().unwrap() = Some(self.build(&deployment));
        }
        let services = self.services()?;
        self.connect_active(&services);
        Ok(self.status_value(false))
    }
    fn screen_available(&self) -> bool {
        self.modules.screen && self.personal_device_available()
    }
    fn personal_device_available(&self) -> bool {
        self.sharing_available()
            && self.authority == super::access::AgentAuthority::PersonalOwner
            && !crate::platform::paths::isolated_host()
    }
    fn device_exec_available(&self) -> bool {
        self.modules.execute.is_some()
            && self.personal_device_available()
            && crate::platform::process::unprivileged_user()
    }

    fn set_device_exec(&self, enabled: bool) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let grant = if enabled {
            if !self.device_exec_available() || self.sharing().paused {
                return Err(SHARING_UNAVAILABLE.into());
            }
            let (_, session) = self.session(&services)?;
            let owner = services
                .presence
                .lock()
                .unwrap()
                .clone()
                .filter(|o| o.account_id == session.user_id)
                .ok_or("Sign in on this computer first.")?;
            if self.sharing().active.as_ref().is_some_and(|o| o != &owner) {
                return Err(SHARING_UNAVAILABLE.into());
            }
            Some((owner, uuid::Uuid::new_v4().to_string()))
        } else {
            None
        };
        self.save(|s| {
            if let Some((owner, _)) = &grant {
                s.active = Some(owner.clone());
            }
            s.device_exec = grant.clone();
        })?;
        let ssh = services.ssh.lock().unwrap().clone();
        if let Some(ssh) = ssh {
            ssh.set_device_grant(grant.and_then(|(o, id)| {
                (o.device_id == ssh.identity.device && o.account_id == ssh.identity.account)
                    .then_some(id)
            }));
        } else if enabled {
            // Upgrade an announcement-only socket without requiring a shared folder.
            services.connector.stop();
            self.connect_active(&services);
        }
        self.emit("status", self.status_value(false));
        Ok(self.status())
    }

    fn set_screen(&self, mode: &str) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let grant = match mode {
            "off" => None,
            "view" | "control" if self.screen_available() => {
                let services = self.services()?;
                let (_, session) = self.session(&services)?;
                let owner = services
                    .presence
                    .lock()
                    .unwrap()
                    .clone()
                    .or_else(|| self.sharing().active)
                    .filter(|o| o.account_id == session.user_id)
                    .ok_or("Sign in on this computer first.")?;
                Some(super::screen::Grant {
                    owner,
                    control: mode == "control",
                    revision: uuid::Uuid::new_v4().to_string(),
                })
            }
            _ => return Err(SHARING_UNAVAILABLE.into()),
        };
        self.save(|s| s.screen = grant)?;
        self.emit("status", self.status_value(false));
        Ok(self.status())
    }
    fn status_value(&self, folders: bool) -> Value {
        let sharing = self.sharing();
        let services = self.services.lock().unwrap().clone();
        let connection = services
            .as_ref()
            .map(|s| s.connector.status())
            .unwrap_or_default();
        let Connection {
            state,
            device,
            tunnels,
            last_access,
        } = connection;
        let registered = services
            .as_ref()
            .and_then(|s| s.presence.lock().unwrap().clone());
        let recovery = services
            .as_ref()
            .and_then(|s| s.recovery.lock().unwrap().clone());
        let previous = services.as_ref().and_then(|s| {
            let proof = s.previous.lock().unwrap();
            let (current, old) = proof.as_ref()?;
            (Some(current) == registered.as_ref()).then(|| old.clone())
        });
        let screen_mode = self.screen_available().then(|| {
            let owner = registered.as_ref().or(sharing.active.as_ref());
            match sharing
                .screen
                .as_ref()
                .filter(|grant| Some(&grant.owner) == owner)
            {
                Some(grant) if grant.control => "control",
                Some(_) => "view",
                None => "off",
            }
        });
        let mut status = json!({
            "hostProtocol": super::control::HOST_PROTOCOL,
            "appVersion": self.app_version,
            "hostVersion": self.modules.host_version,
            "hostProfile": self.modules.profile(),
            "hostModules": self.modules.installed(),
            "hostDeployment": match self.authority {
                super::access::AgentAuthority::PersonalOwner => "personal",
                super::access::AgentAuthority::CloudOwner => "cloud",
                super::access::AgentAuthority::Guest => "guest",
            },
            "screenMode": screen_mode,
            "deviceExec": self.device_exec_available().then(|| sharing.device_exec.as_ref()
                .is_some_and(|(owner,_)| Some(owner) == registered.as_ref().or(sharing.active.as_ref()))),
            "screenViewing": services.as_ref().is_some_and(|s|s.connector.viewing()),
            "machineId": self.machine_id, // legacy IPC
            "stableDeviceId": self.machine_id, "registrationId": device,
            "instanceId": self.instance_id,
            "reconnectAccount": recovery.as_ref().map(|r| &r.account),
            "state": state.as_str(), "deviceId": device, "activeRequests": 0, "watching": 0,
            "tunnels": tunnels, "lastAccessAt": last_access,
            "running": services
                .as_ref()
                .and_then(|s| s.ssh.lock().unwrap().as_ref().map(HostSsh::running))
                .unwrap_or_default(),
            "paused": sharing.paused, "active": sharing.active, "deployment": sharing.deployment,
            "homePending": services.as_ref().is_some_and(|s| s.home_pending.load(std::sync::atomic::Ordering::Acquire)),
            "registered": registered, "previousRegistration": previous.or_else(|| recovery.and_then(|r| r.previous)),
            "supported": self.supported,
            "personalOwner": self.authority == super::access::AgentAuthority::PersonalOwner
                && self.sharing_available() && self.supported.allows(super::protocol::Capability::Agent),
            "sandbox": self.sandbox.as_ref().and_then(|s| s.mechanism.as_ref()).map(|m| m.name()),
        });
        if folders {
            let rows = match (&services, &sharing.active) {
                (Some(services), Some(owner)) if self.supported.read => {
                    services.registry.list(owner)
                }
                _ => vec![],
            };
            status["folders"] = rows
                .into_iter()
                .map(|r| {
                    json!({"folderId": r.folder_id, "name": r.name, "writable": r.writable,
                        "personalHome": services.as_ref().is_some_and(|s| s.registry.verified_home(&r)),
                        "rootPath": r.root_path, "execution": r.execution})
                })
                .collect();
        }
        status
    }
    pub fn status(&self) -> Value {
        self.status_value(true)
    }
    pub fn identity_existing(&self, account: &str) -> Result<Option<Owner>, String> {
        Ok(self.services()?.identity.existing_for(account))
    }
    /// Registers this computer for the signed-in person (`POST /hosts/devices`).
    pub fn identity_register(&self, name: &str, platform: &str) -> Result<Owner, String> {
        self.register_device(name, platform, true, None)
    }

    fn register_device(
        &self,
        name: &str,
        platform: &str,
        explicit: bool,
        expected: Option<&PersonSession>,
    ) -> Result<Owner, String> {
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        if expected.is_some_and(|s| s != &session) {
            return Err("The sign-in changed.".into());
        }
        if self.authority == super::access::AgentAuthority::PersonalOwner
            && self.machine_id.is_none()
        {
            return Err("Cannot read the local DeviceId.".to_owned());
        }
        let name: String = name.chars().take(120).collect();
        let request = |body: Value| {
            let binding = body.get("identity").is_some();
            let reply = person.register_device(&session, body)?;
            if binding && reply.get("registration_id").is_none() {
                return Err("Cloud did not confirm the DeviceId.".to_owned());
            }
            if let Some(registration) = reply.get("registration_id") {
                if reply["device_id"] != json!(self.machine_id) {
                    return Err("Cloud returned a different DeviceId.".to_owned());
                }
                return registration
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "Invalid Host registration.".to_owned());
            }
            reply["device_id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Device registration returned an invalid ID.".to_owned())
        };
        let label = Some((name.clone(), platform.to_owned()));
        let owner = services.identity.register_named(
            &session.user_id,
            explicit,
            label,
            self.machine_id,
            |key, proof| {
                let mut payload = json!({"public_key":key, "name":name, "platform":platform});
                if let Some(proof) = proof {
                    payload["identity"] = proof;
                }
                request(payload)
            },
        )?;
        // A failed metadata refresh must not break existing machines on an
        // older Cloud. A pending key change, however, must finish first.
        if services
            .identity
            .refresh(&owner, &name, platform, false, request)?
        {
            self.disconnect(&services);
        }
        Ok(owner)
    }

    /// Explicit local action. Never rotate on a timeout, login, or profile change.
    fn rotate_device_key(&self, device: &str) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let owner = services
            .presence
            .lock()
            .unwrap()
            .clone()
            .filter(|o| o.account_id == session.user_id && o.device_id == device)
            .ok_or("Sign in on this computer before changing its key.")?;
        let name = crate::platform::environment::hostname();
        let name: String = if name.trim().is_empty() {
            "PuppyOne".into()
        } else {
            name.chars().take(120).collect()
        };
        let result = services
            .identity
            .refresh(&owner, &name, platform(), true, |body| {
                let reply = person.register_device(&session, body)?;
                reply["device_id"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or("Missing device ID.".into())
            });
        // Even an ambiguous reply may have fenced the old SSH key. Drop the
        // old tunnels and force presence to recover the staged transition.
        self.disconnect(&services);
        if result.is_ok() && person.session().as_ref() == Some(&session) {
            *services.presence.lock().unwrap() = Some(owner);
            self.connect_active(&services);
        }
        self.emit("status", self.status_value(false));
        result.map(|_| json!({"deviceId":device}))
    }
    /// A deliberate local action only. A revoked session cannot authorize even
    /// an existing profile. Never fall back to creating a duplicate on error.
    fn reconnect(&self, account: &str, generation: &str, name: &str) -> Result<Value, String> {
        if self.authority != super::access::AgentAuthority::PersonalOwner {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let _guard = self.serial.lock().unwrap();
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let changed = "The sign-in changed.";
        if session.user_id != account
            || session.session_generation != generation
            || self.sharing().active.is_some()
            || services.presence.lock().unwrap().is_some()
        {
            return Err(changed.into());
        }
        let recovery = services.identity.recovery(account)?.ok_or(changed)?;
        let prior = recovery.previous.as_ref();
        let valid = person.verify_recovery(&session, prior.map(|o| o.device_id.as_str()))?;
        if person.session().as_ref() != Some(&session) || self.session(&services)?.1 != session {
            return Err(changed.into());
        }
        if let Some(owner) = prior.filter(|_| valid) {
            let machine = self.machine_id.ok_or("Missing machine identity.")?;
            services.identity.recover_previous(owner, machine)?;
            return Ok(json!({"restart": true}));
        }
        if valid {
            return Err("Check the previous registration before reconnecting.".into());
        }
        let owner = self.register_device(name, platform(), true, Some(&session))?;
        if owner.account_id != account || person.session().as_ref() != Some(&session) {
            return Err(changed.into());
        }
        *services.recovery.lock().unwrap() = None;
        *services.presence.lock().unwrap() = Some(owner);
        self.connect_active(&services);
        self.emit("status", self.status_value(false));
        Ok(json!({"restart": false}))
    }

    /// Authenticate the personal desktop independently of its shared paths.
    /// The App's API broker and the lease each prove their own identity.
    fn ensure_presence(
        &self,
        account: &str,
        generation: &str,
        name: &str,
        offer_home: bool,
    ) -> Result<Value, String> {
        if self.authority != super::access::AgentAuthority::PersonalOwner {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let check = || {
            let (_, session) = self.session(&services)?;
            if session.user_id != account || session.session_generation != generation {
                return Err("The sign-in changed.".to_owned());
            }
            Ok(())
        };
        check()?;
        let sharing = self.sharing();
        let previous = services.presence.lock().unwrap().clone();
        if sharing
            .active
            .as_ref()
            .or(previous.as_ref())
            .is_some_and(|o| o.account_id != account)
        {
            self.disconnect(&services);
            self.save(|s| {
                s.active = None;
                s.screen = None;
                s.device_exec = None;
            })?;
        }
        if let Some(stale) = sharing.active.as_ref().or(previous.as_ref())
            && stale.account_id == account
            && services.identity.retired(account)
        {
            self.retire_registration(&services, stale);
        }
        let recovery = services.identity.recovery(account)?;
        let needs_reconnect = recovery.is_some();
        let changed = {
            let mut current = services.recovery.lock().unwrap();
            let changed = *current != recovery;
            *current = recovery;
            changed
        };
        if needs_reconnect {
            if changed {
                self.emit("status", self.status_value(false));
            }
            return Err("Reconnect this computer first.".into());
        }
        let owner = self.register_device(name, platform(), false, None)?;
        check()?;
        if owner.account_id != account {
            return Err("The sign-in changed.".into());
        }
        if previous.as_ref() != Some(&owner) {
            let historical = services.identity.previous_registration(&owner);
            check()?;
            *services.previous.lock().unwrap() = historical.map(|old| (owner.clone(), old));
        }
        let mut retry = false;
        if offer_home
            && self.personal_home.is_some()
            && services.identity.allow_initial_home(&owner)
        {
            if self.sharing().paused {
                retry = true;
            } else {
                let registration = self.register_personal_home(&services, &owner, true);
                check()?;
                match registration {
                    Ok(Some(_)) if self.sharing().active.as_ref() != Some(&owner) => {
                        // Promote an existing presence-only lease to a serving one.
                        self.save(|s| s.active = Some(owner.clone()))?;
                        services.connector.stop();
                    }
                    Err(_) => retry = true,
                    _ => {}
                }
            }
        }
        services
            .home_pending
            .store(retry, std::sync::atomic::Ordering::Release);
        *services.presence.lock().unwrap() = Some(owner);
        self.connect_active(&services);
        Ok(self.status())
    }

    /// The path never leaves this computer. Sign the operation and its exact
    /// scope so a visitor cannot turn first use into an explicit re-grant.
    fn register_personal_home(
        &self,
        services: &Services,
        owner: &Owner,
        initial: bool,
    ) -> Result<Option<(String, PathBuf)>, String> {
        let (person, session) = self.session(services)?;
        if self.authority != super::access::AgentAuthority::PersonalOwner
            || !self.sharing_available()
            || self.sharing().paused
            || session.user_id != owner.account_id
            || !self.supported.allows(super::protocol::Capability::Agent)
        {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let device = &owner.device_id;
        let mode = if initial { "initial" } else { "selected" };
        services.registry.register_home(owner, initial, |folder| {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_secs();
            let proof = services.identity.sign(
                owner,
                &format!(
                    "puppyone-personal-home-v1\n{}\n{device}\n{folder}\n{mode}\n{timestamp}",
                    owner.account_id
                ),
            )?;
            let reply = person.api(
                "POST",
                &format!("/hosts/devices/{device}/folders"),
                Some(json!({"folder_id":folder, "name":"Home", "writable":true,
                    "personal_home":mode, "timestamp":timestamp, "signature":proof})),
            )?;
            if person.session().as_ref() != Some(&session) {
                return Err("The sign-in changed.".into());
            }
            if initial && reply["skipped"] == true {
                return Ok(false);
            }
            if reply["is_home"] != true || reply["folder_id"] != folder {
                return Err("Folder registration returned a different identity.".into());
            }
            Ok(true)
        })
    }

    fn disconnect(&self, services: &Services) {
        *services.presence.lock().unwrap() = None;
        *services.owner.lock().unwrap() = None;
        services.connector.stop();
        if let Some(ssh) = services.ssh.lock().unwrap().take() {
            ssh.shutdown();
        }
    }

    /// The device this computer enrolled as (a cloud computer), if it has.
    pub fn enrolled(&self) -> Option<Owner> {
        self.services().ok()?.identity.enrolled()
    }
    /// Enrolls this cloud computer with its one-time code and shares `root`
    /// as `folder_name` for its owner's Agents, then connects as the device.
    /// `enroll(public_key, folder_id)` is the Cloud's
    /// `POST /hosts/devices/enroll`; no person signs in.
    pub fn enroll(
        &self,
        root: &Path,
        folder_name: &str,
        enroll: impl FnOnce(&str, &str) -> Result<Enrolled, String>,
    ) -> Result<Owner, String> {
        let services = self.services()?;
        let proposed = uuid::Uuid::new_v4().to_string();
        let mut folder = None;
        let owner = services.identity.enroll(|public_key| {
            let enrolled = enroll(public_key, &proposed)?;
            folder = Some(enrolled.folder_id);
            Ok((enrolled.account_id, enrolled.device_id))
        })?;
        let Some(folder) = folder else {
            // Enrolled before, its folder already kept.
            return self.connect(&owner).map(|_| owner);
        };
        // Persist only the services this build was configured to offer. A
        // missing sandbox or Git executable affects availability, not consent.
        let grants = Execution {
            terminal: self.modules.terminal.is_some(),
            git: self.modules.git.is_some(),
            agent: self.modules.agent_runtime,
        };
        services
            .registry
            .adopt(&owner, root, &folder, folder_name, grants)?;
        self.connect(&owner)?;
        Ok(owner)
    }
    pub fn registry_list(&self, owner: &Owner) -> Result<Vec<super::registry::Row>, String> {
        Ok(self.services()?.registry.list(owner))
    }
    pub fn registry_has_active(&self, owner: &Owner) -> Result<bool, String> {
        Ok(self.services()?.registry.has_active(owner))
    }
    /// Shares `root` for the signed-in person's registered device.
    pub fn registry_register(
        &self,
        device: &str,
        root: &Path,
        name: &str,
        writable: bool,
    ) -> Result<Value, String> {
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let owner = Owner {
            account_id: session.user_id,
            device_id: device.to_owned(),
        };
        if self.authority == super::access::AgentAuthority::PersonalOwner {
            if root.parent().is_none() {
                return Err("folder_unavailable".into());
            }
            if super::agent_session::is_home_directory(root) {
                if !writable {
                    return Err("folder_unavailable".into());
                }
                let _serial = self.serial.lock().unwrap();
                let (folder, home) = self
                    .register_personal_home(&services, &owner, false)?
                    .ok_or("folder_unavailable")?;
                return Ok(json!({"folderId":folder, "rootPath":home}));
            }
        }
        if !self.supported.read || (writable && !self.supported.write) {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let (folder, root) =
            services
                .registry
                .register(&owner, root, name, writable, |id, name, writable| {
                    let reply = person.api(
                        "POST",
                        &format!("/hosts/devices/{device}/folders"),
                        Some(json!({"folder_id": id, "name": name, "writable": writable})),
                    )?;
                    reply["folder_id"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "Folder registration returned a different identity.".into())
                })?;
        self.emit("status", self.status_value(false));
        Ok(json!({"folderId": folder, "rootPath": root}))
    }
    /// Only the signed-in desktop on the sharing computer can finish an
    /// owner grant. Never accept an account, path or role from the remote UI.
    pub fn enable_owner_path(&self, owner: &Owner, folder: &str) -> Result<bool, String> {
        let services = self.services()?;
        let (_, session) = self.session(&services)?;
        let _serial = self.serial.lock().unwrap();
        let sharing = self.sharing();
        if self.authority != super::access::AgentAuthority::PersonalOwner
            || !self.supported.allows(super::protocol::Capability::Agent)
            || session.user_id != owner.account_id
            || sharing.active.as_ref() != Some(owner)
            || sharing.paused
            || sharing.deployment.as_ref() != Some(&services.deployment)
            || services.identity.key(owner).is_err()
        {
            return Err(SHARING_UNAVAILABLE.into());
        }
        services.registry.enable_owner_path(owner, folder)?;
        self.enforce(&services, folder);
        Ok(true)
    }

    /// The folder's name and editing here; view-only ends what runs there.
    pub fn registry_set_access(
        &self,
        owner: &Owner,
        folder: &str,
        name: &str,
        writable: bool,
    ) -> Result<bool, String> {
        let services = self.services()?;
        if writable && !self.supported.write {
            return Err(SHARING_UNAVAILABLE.into());
        }
        let changed = services
            .registry
            .set_access(owner, folder, name, writable)?;
        if !writable {
            self.enforce(&services, folder);
        }
        Ok(changed)
    }
    pub fn registry_set_execution(
        &self,
        owner: &Owner,
        folder: &str,
        execution: Execution,
    ) -> Result<bool, String> {
        let services = self.services()?;
        if !self.supported.permits_execution(execution) {
            return Err("sandbox_unavailable".into());
        }
        services.registry.set_execution(owner, folder, execution)?;
        self.enforce(&services, folder);
        Ok(true)
    }
    /// Stops sharing a folder: denied here, sessions end, then the Cloud is told.
    pub fn registry_remove(&self, device: &str, folder: &str) -> Result<Option<PathBuf>, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        let (person, session) = self.session(&services)?;
        let owner = Owner {
            account_id: session.user_id,
            device_id: device.to_owned(),
        };
        let removed = services.registry.remove(&owner, folder, || {
            // Local denial is durable now. Interrupt guests before waiting
            // for a possibly offline control plane.
            self.enforce(&services, folder);
            person
                .api(
                    "DELETE",
                    &format!("/hosts/devices/{device}/folders/{folder}"),
                    None,
                )
                .map(|_| ())
        });
        if self.sharing().active.as_ref() == Some(&owner)
            && !services.registry.has_active(&owner)
            && self.sharing().device_exec.is_none()
        {
            *services.owner.lock().unwrap() = None;
            services.connector.stop();
            if let Some(ssh) = services.ssh.lock().unwrap().take() {
                ssh.shutdown();
            }
            self.save(|s| {
                s.active = None;
                s.screen = None;
                s.device_exec = None;
            })?;
            self.connect_active(&services);
        }
        self.emit("status", self.status_value(false));
        removed
    }
    /// Start (or resume) sharing for this account's registered device.
    pub fn connect(&self, owner: &Owner) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        let services = self.services()?;
        if self.sharing().active.as_ref() != Some(owner) {
            services.connector.stop();
            if let Some(ssh) = services.ssh.lock().unwrap().take() {
                ssh.shutdown();
            }
            self.save(|s| s.active = Some(owner.clone()))?;
            if self.authority == super::access::AgentAuthority::PersonalOwner {
                *services.presence.lock().unwrap() = Some(owner.clone());
            }
        }
        if self.sharing().paused {
            self.emit("status", self.status_value(false));
            return Ok(json!({"deviceId": owner.device_id, "paused": true}));
        }
        self.connect_active(&services);
        Ok(json!({"deviceId": owner.device_id}))
    }
    /// The person here signed out or switched accounts: stop until they return.
    pub fn stop_sharing(&self) -> Result<bool, String> {
        let _serial = self.serial.lock().unwrap();
        if let Ok(services) = self.services() {
            self.disconnect(&services);
        }
        self.save(|s| {
            s.active = None;
            s.screen = None;
            s.device_exec = None;
        })?;
        self.emit("status", self.status_value(false));
        Ok(true)
    }
    pub fn set_paused(&self, paused: bool) -> Result<Value, String> {
        let _serial = self.serial.lock().unwrap();
        self.save(|s| s.paused = paused)?;
        if let Ok(services) = self.services() {
            if paused {
                services.connector.stop();
                if let Some(ssh) = services.ssh.lock().unwrap().as_ref() {
                    ssh.shutdown();
                }
            } else {
                self.connect_active(&services);
            }
        }
        self.emit("status", self.status_value(false));
        Ok(json!({"paused": paused}))
    }
    /// "Stop all": every remote session here ends.
    pub fn exec_stop_all(&self) -> bool {
        if let Ok(services) = self.services()
            && let Some(ssh) = services.ssh.lock().unwrap().as_ref()
        {
            ssh.close_all();
        }
        true
    }
    /// System sleep (`service.suspend`): the device connection drops its
    /// socket and waits for the wake.
    pub fn suspend(&self) {
        if let Ok(services) = self.services() {
            services.connector.suspend();
        }
    }
    /// Wake or an unlocked screen (`service.wake`): reconnect at once.
    pub fn wake(&self) {
        if let Ok(services) = self.services() {
            services.connector.wake();
        }
    }
    pub fn dispose(&self) {
        // Stopping reports its status, which reads the services again.
        let services = self.services.lock().unwrap().take();
        if let Some(services) = services {
            services.connector.stop();
            let ssh = services.ssh.lock().unwrap().take();
            if let Some(ssh) = ssh {
                ssh.shutdown();
            }
        }
    }

    /// One control-channel call by its TypeScript name (`methods`).
    pub fn call(self: &Arc<Self>, method: &str, params: &Value) -> Result<Value, String> {
        let owner = || -> Result<Owner, String> {
            serde_json::from_value(params.clone()).map_err(|_| "Invalid device.".to_owned())
        };
        let text = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
        fn value<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
            result.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        // Do not expose retained folder grants when Files was not selected.
        if self.modules.files.is_none()
            && self.modules.execute.is_some()
            && !matches!(
                method,
                "configure"
                    | "status"
                    | "ensurePresence"
                    | "reconnect"
                    | "rotateDeviceKey"
                    | "identityExisting"
                    | "setDeviceExec"
                    | "setScreenAccess"
                    | "stopSharing"
                    | "setPaused"
                    | "execStopAll"
            )
        {
            return Err(SHARING_UNAVAILABLE.into());
        }
        if method == "setDeviceExec" {
            return self.set_device_exec(params["enabled"].as_bool().ok_or("Invalid setting.")?);
        }
        if method == "setScreenAccess" && !self.modules.screen {
            return Err(SHARING_UNAVAILABLE.into());
        }
        if method == "setScreenAccess" {
            return self.set_screen(&text("mode"));
        }
        let methods = self.methods.lock().unwrap().clone();
        if let Some(answer) = methods.and_then(|methods| methods(method, params)) {
            return answer;
        }
        if !self.sharing_available() {
            return match method {
                "status" => Ok(self.status()),
                // Pausing and stopping are always allowed: they only take away.
                "setPaused" => self.set_paused(params["paused"] == true),
                "execStopAll" => Ok(json!(self.exec_stop_all())),
                // The App tells every host its Cloud; one that does not share ignores it.
                "configure" => Ok(Value::Null),
                _ => Err(SHARING_UNAVAILABLE.into()),
            };
        }
        match method {
            "configure" => self.configure(&text("apiBase")),
            "status" => Ok(self.status()),
            "ensurePresence" => self.ensure_presence(
                &text("accountId"),
                &text("generation"),
                &text("name"),
                params["personalHome"] == true,
            ),
            "reconnect" => self.reconnect(&text("accountId"), &text("generation"), &text("name")),
            "rotateDeviceKey" => self.rotate_device_key(&text("deviceId")),
            "identityExisting" => value(self.identity_existing(&text("accountId"))),
            "identityRegister" => value(self.identity_register(&text("name"), &text("platform"))),
            method if method.starts_with("registry") => {
                let files = self.modules.files.ok_or(SHARING_UNAVAILABLE)?;
                (files.control)(self, method, params)
            }
            "connect" => self.connect(&owner()?),
            "stopSharing" => value(self.stop_sharing()),
            "setPaused" => self.set_paused(params["paused"] == true),
            "execStopAll" => Ok(json!(self.exec_stop_all())),
            "execEnforce" => {
                let services = self.services()?;
                self.enforce(&services, &text("folderId"));
                Ok(json!(true))
            }
            _ => Err("Unknown method.".into()),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/service.rs"]
mod integration_tests;
