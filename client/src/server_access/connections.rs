//! The access side (`host-ssh-client.mjs`, `remote-host-client.mjs`): folders
//! on the owner's other computers. One SSH connection per folder inside a
//! Cloud byte tunnel; for each connection a fresh Ed25519 key, a five-minute
//! certificate from the Cloud for that device, and the host key checked
//! against the one the Cloud registered. The Cloud relays bytes it cannot
//! read. Reads may retry a lost connection; a mutation is sent once and an
//! uncertain result is reported, never replayed.
use super::{
    ServerError,
    files::FilesClient,
    protocol::{Capability, Request},
    ssh::{Access, new_key, public_line},
};
use po_transport::auth::Cancellation;
use futures_util::StreamExt;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;

pub use po_transport::relay::runtime;

use crate::application::computers::{Device, RelayRoute, valid_id};
#[cfg(test)]
use crate::application::computers::parse_catalog;
use po_transport::relay::{AccessGateway, CertificateScope, Socket, TunnelTarget, bytes};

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

/// The owner supplies the inventory reader for this account. The pool can
/// revalidate before a dial without knowing how the Cloud lists computers.
pub(crate) type InventoryReader = fn(&dyn AccessGateway) -> Result<Vec<Device>, ServerError>;

/// The access side's connections, one per folder.
pub struct ServerConnections {
    cloud: Arc<dyn AccessGateway>,
    inventory: InventoryReader,
    lifetime: Cancellation,
    slots: Mutex<HashMap<String, Slot>>,
    // Folder UUIDs are immutable within a deployment and account. Keep the
    // binding across tunnel eviction, for both the file and Agent channels.
    devices_by_folder: Mutex<HashMap<String, String>>,
    // In-memory hints belong to this login's connection pool only.
    display_paths: Mutex<HashMap<String, String>>,
    retry_delays: Vec<Duration>,
}
impl ServerConnections {
    pub(crate) fn scoped(
        cloud: Arc<dyn AccessGateway>,
        lifetime: Cancellation,
        inventory: InventoryReader,
    ) -> Arc<Self> {
        let servers = Arc::new(Self {
            cloud,
            inventory,
            lifetime,
            slots: Mutex::default(),
            devices_by_folder: Mutex::default(),
            display_paths: Mutex::default(),
            retry_delays: vec![Duration::from_millis(250), Duration::from_secs(1)],
        });
        Self::spawn_idle_reaper(Arc::downgrade(&servers));
        servers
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
                let Some(servers) = weak.upgrade() else {
                    break;
                };
                servers.evict_idle_tunnels(IDLE_TUNNEL_TIMEOUT).await;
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
    pub(super) fn check_login(&self) -> Result<(), ServerError> {
        self.lifetime
            .check()
            .map_err(|_| ServerError::new("cancelled"))
    }

    /// Dropping a blocked network operation alone does not stop a thread
    /// in a platform adapter. Ignore its result as soon as the owner leaves.
    async fn while_active<T>(
        &self,
        work: impl Future<Output = Result<T, ServerError>>,
    ) -> Result<T, ServerError> {
        tokio::select! {
            biased;
            _ = self.lifetime.cancelled() => Err(ServerError::new("cancelled")),
            result = work => {
                self.check_login()?;
                result
            }
        }
    }

    pub(crate) fn retire(&self) {
        self.lifetime.cancel();
        self.close_all();
        self.devices_by_folder.lock().unwrap().clear();
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn AccessGateway) -> Result<T, ServerError> + Send + 'static,
    ) -> Result<T, ServerError> {
        let cloud = self.cloud.clone();
        self.while_active(async move {
            tokio::task::spawn_blocking(move || work(cloud.as_ref()))
                .await
                .map_err(|_| ServerError::new("network_unavailable"))?
        })
        .await
    }
    /// A passive read cannot change existing routes. Its owner must first
    /// check the directory ticket and sign-in binding.
    pub(crate) async fn inventory(&self) -> Result<Vec<Device>, ServerError> {
        self.blocking(self.inventory).await
    }

    /// Recheck the owner's inventory during connection setup.
    pub async fn catalog(&self) -> Result<Vec<Device>, ServerError> {
        let devices = self.inventory().await?;
        self.observe_catalog(&devices);
        Ok(devices)
    }
    /// A new route fences old cached SSH connections. A device's Path
    /// binding survives reconnect. Never wait for a slot opening this catalog.
    pub fn observe_catalog(&self, devices: &[Device]) {
        if self.lifetime.is_cancelled() {
            return;
        }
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
        // A cloud computer's stable address is `vm:<project>`, not a UUID.
        if !valid_id(device.strip_prefix("vm:").unwrap_or(device)) || !valid_id(folder) {
            return Err(ServerError::new("invalid_request"));
        }
        let mut bindings = self.devices_by_folder.lock().unwrap();
        self.check_login()?;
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
        target: Option<&super::execute::Target>,
    ) -> Result<(Access, Option<FolderScope>), ServerError> {
        self.while_active(self.connect_for(folder, target, Capability::Read))
            .await
    }

    async fn connect_for(
        &self,
        folder: &str,
        target: Option<&super::execute::Target>,
        need: Capability,
    ) -> Result<(Access, Option<FolderScope>), ServerError> {
        let devices = self.catalog().await?;
        let computer = target.is_some_and(|t| t.purpose == CertificateScope::ExecuteOnComputer);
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
        let tunnel = if computer {
            TunnelTarget::Computer(device.registration().to_owned())
        } else {
            TunnelTarget::Folder(folder.to_owned())
        };
        let access = self
            .dial(device, folder, target.map(|t| t.purpose), tunnel)
            .await?;
        Ok((access, scope))
    }

    pub(super) async fn connect_apps(&self, device: &Device) -> Result<Access, ServerError> {
        use crate::application::computers::{Availability, Operation};
        let mut rows = self
            .catalog()
            .await?
            .into_iter()
            .filter(|d| d.id == device.id);
        let current = rows
            .next()
            .ok_or_else(|| ServerError::new("device_offline"))?;
        if rows.next().is_some()
            || current.registration() != device.registration()
            || current.availability(Operation::Apps) != Availability::ProbeRequired
        {
            return Err(ServerError::new("not_allowed"));
        }
        self.while_active(self.dial(
            &current,
            "",
            Some(CertificateScope::Apps),
            TunnelTarget::Apps(current.registration().to_owned()),
        ))
        .await
    }

    async fn dial(
        &self,
        device: &Device,
        resource: &str,
        purpose: Option<CertificateScope>,
        tunnel: TunnelTarget,
    ) -> Result<Access, ServerError> {
        let key = new_key();
        let (id, line) = (device.registration().to_owned(), public_line(&key));
        let scoped = purpose.map(|p| (resource.to_owned(), p));
        let issued = self
            .blocking(move |cloud| match scoped {
                Some((_, CertificateScope::Apps)) => cloud.apps_certificate(&id, &line),
                Some((grant, CertificateScope::ExecuteOnComputer)) => {
                    cloud.device_certificate(&id, &grant, &line)
                }
                Some((folder, CertificateScope::ExecuteInFolder)) => {
                    cloud.exec_certificate(&id, &folder, &line)
                }
                Some((folder, CertificateScope::Read)) => {
                    cloud.read_certificate(&id, &folder, &line)
                }
                None => cloud.certificate(&id, &line),
            })
            .await?;
        let (Some(certificate), Some(host_key)) =
            (issued["certificate"].as_str(), issued["host_key"].as_str())
        else {
            return Err(ServerError::new("folder_unavailable"));
        };
        let mut login = resource.to_owned();
        if let Some(purpose) = purpose {
            // Reject a silent downgrade before opening a tunnel. The Server verifies
            // the CA signature, exact account and device during authentication.
            let cert = russh::keys::Certificate::from_openssh(certificate.trim())
                .map_err(|_| ServerError::new("not_allowed"))?;
            let (_, binding) = cert
                .key_id()
                .strip_prefix(purpose.prefix())
                .and_then(|key| key.strip_prefix(':'))
                .and_then(|key| key.split_once(':'))
                .filter(|(owner, _)| !owner.is_empty())
                .ok_or_else(|| ServerError::new("not_allowed"))?;
            if purpose == CertificateScope::Apps && valid_id(binding) {
                login = binding.to_owned();
            }
            if login.is_empty()
                || binding != login
                || !cert
                    .valid_principals()
                    .iter()
                    .any(|p| p == device.registration())
                || cert.public_key() != key.public_key().key_data()
            {
                return Err(ServerError::new("not_allowed"));
            }
        }
        let gateway = issued["gateway_url"].as_str().map(str::to_owned);
        let mut socket = self
            .blocking(move |cloud| cloud.tunnel(&tunnel, gateway.as_deref()))
            .await?;
        ready(&mut socket).await?;
        Access::connect(bytes(socket), &login, key, certificate, host_key).await
    }
    /// The folder's open connection, or a new one.
    pub async fn access(&self, folder: &str) -> Result<Arc<Access>, ServerError> {
        self.access_for(folder, Capability::Read).await
    }

    pub(super) async fn access_for(
        &self,
        folder: &str,
        need: Capability,
    ) -> Result<Arc<Access>, ServerError> {
        if !valid_id(folder) {
            return Err(ServerError::new("invalid_request"));
        }
        let folder = folder.to_lowercase();
        let slot = {
            let mut slots = self.slots.lock().unwrap();
            self.check_login()?;
            slots.entry(folder.clone()).or_default().clone()
        };
        // The same folder can be removed and opened again while an SSH
        // handshake is in progress. A matching grant on an old slot is stale.
        let still_open = |scope: &FolderScope| {
            !self.lifetime.is_cancelled()
                && self
                    .slots
                    .lock()
                    .unwrap()
                    .get(&folder)
                    .is_some_and(|active| Arc::ptr_eq(active, &slot))
                && slot.latest.lock().unwrap().as_ref() == Some(scope)
        };
        let mut current = slot.open.lock().await;
        if let Some(open) = current.as_mut().filter(|e| !e.access.is_closed()) {
            if !still_open(&open.scope) {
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
        let (access, scope) = self
            .while_active(self.connect_for(&folder, None, need))
            .await?;
        let scope = scope.ok_or_else(|| ServerError::new("folder_unavailable"))?;
        if !still_open(&scope) {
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

    /// Read through a single already-authorized Agent connection, if any.
    /// Never start a tunnel, bind a folder or guess between multiple folders.
    pub(crate) async fn existing_agent_session(
        &self,
        device: &str,
    ) -> Option<super::agent_session::RemoteAgentSessionClient> {
        self.check_login().ok()?;
        let (slot, scope, access) = {
            let slots = self.slots.lock().unwrap();
            let mut matching = slots.values().filter_map(|slot| {
                let guard = slot.open.try_lock().ok()?;
                let entry = guard.as_ref()?;
                (entry.scope.device.eq_ignore_ascii_case(device)
                    && entry.scope.access.allows(Capability::Agent)
                    && !entry.access.is_closed()
                    && slot.latest.lock().unwrap().as_ref() == Some(&entry.scope))
                .then(|| (slot.clone(), entry.scope.clone(), entry.access.clone()))
            });
            let found = matching.next()?;
            if matching.next().is_some() {
                return None;
            }
            found
        };
        let session = self.while_active(access.agent_session()).await.ok()?;
        let active = self
            .slots
            .lock()
            .unwrap()
            .values()
            .any(|s| Arc::ptr_eq(s, &slot));
        (active && slot.latest.lock().unwrap().as_ref() == Some(&scope)).then_some(session)
    }

    /// Display only. Never interpret a peer's native path on this computer.
    pub fn display_path(&self, device: &str, folder: &str) -> Option<String> {
        self.check_login().ok()?;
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
    /// One file request. Reads retry a lost connection or a slow Server twice;
    /// a mutation is sent once.
    pub async fn request(&self, folder: &str, request: &Request) -> Result<Value, ServerError> {
        let attempts = if request.mutating() {
            1
        } else {
            self.retry_delays.len() + 1
        };
        let mut last = ServerError::new("network_unavailable");
        for attempt in 0..attempts {
            self.check_login()?;
            let outcome = async {
                self.access_for(folder, request.required_capability())
                    .await?
                    .files()
                    .await?
                    .request(request)
                    .await
            }
            .await;
            // A write already in flight may have been applied. Never replay
            // it, and do not return the old login's data to a new owner.
            if self.lifetime.is_cancelled() {
                return Err(ServerError {
                    outcome_unknown: request.mutating(),
                    ..ServerError::new("cancelled")
                });
            }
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
                    tokio::select! {
                        _ = self.lifetime.cancelled() => return Err(ServerError::new("cancelled")),
                        _ = tokio::time::sleep(self.retry_delays[attempt]) => {}
                    }
                }
            }
        }
        Err(last)
    }
    /// Streams the folder's changes to `emit` until it returns false. A
    /// retryable outage reconnects with backoff and then asks for a rescan;
    /// a refusal ends the watch.
    pub async fn watch(&self, folder: &str, emit: impl Fn(FolderEvent) -> bool) {
        tokio::select! {
            biased;
            _ = self.lifetime.cancelled() => {}
            _ = self.watch_active(folder, |event| !self.lifetime.is_cancelled() && emit(event)) => {}
        }
    }

    async fn watch_active(&self, folder: &str, emit: impl Fn(FolderEvent) -> bool) {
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
#[path = "../../../tests/regression/computers/integration/po_client/server_access/connections.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "../../../tests/regression/computers/unit/po_client/server_access/selection.rs"]
mod unit_tests;
