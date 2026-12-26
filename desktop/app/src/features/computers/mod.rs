//! Folders on the owner's other computers as the window offers them
//! (`useHostCatalog`, `host-ipc.mjs`): the account's computers and what
//! each offers, read while the Homepage shows (again every 30 s and when
//! the window comes forward), and the access side's connections for that
//! account. Opening another computer's folder needs no device key, so it
//! works where this computer cannot share its own. The folders this
//! computer opened recently are kept for restoring a window ([`recents`]).
mod agent_scope;
mod attachment;
pub(crate) use attachment::AttachmentRoot;
mod bootstrap;
mod computer_access;
mod server_process;
mod server_connection;
mod recents;
mod status_feed;
mod status_reporter;
mod tools;
mod visibility;
use po_client::cloud_access::devices::status::is_removed;
#[allow(unused_imports)]
pub use crate::agent::contract::session_status::HOST_VIRTUAL_WINDOW_ID;
#[allow(unused_imports)]
pub use status_feed::{
    ServerStatusFeed, global as server_status_feed, read as read_status_feed,
};
#[allow(unused_imports)]
pub use status_reporter::{
    LocalRemoteSessionInfo, LocalRemoteSessions, local_remote_sessions, request_status_snapshot,
    sync_status_reporter_account,
};
#[cfg(test)]
pub(crate) use bootstrap::adapt_installation_host_factory;
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) use bootstrap::downcast_model_service;
pub use bootstrap::install as install_server_bootstrap;
#[cfg(any(test, feature = "dev-capture"))]
pub use server_process::in_process as engine_in_process;
pub use server_process::{
    LocalServerEndpoint, connect_window as connect_server_window, run as run_server,
    start as start_server, stop_for_update as stop_server_for_update,
};
pub(crate) use computer_access::this_machine_label;
pub use computer_access::{SharedRow, connection_status, mention_alias, no_folders, permission_labels, presence, shared_rows};
pub use server_connection::{LocalServerConnection, LocalServerStatus, SharedFolder, global as local_server, read as read_link, start_at_login};
pub use recents::Recent;
pub use tools::{ComputerTools, Target, Tool, remote_terminal};

/// `recordRecentHostFolder`: `recent` first, and its account's last open.
pub fn remember(recent: Recent) {
    recents::record(&crate::platform::data_dir(), recent);
}
/// The account's last open folder on another computer, if it has one.
pub fn last_active(api: &str, account: &str) -> Option<Recent> {
    recents::last_active(&crate::platform::data_dir(), api, account)
}
/// `closeRecentHostFolder`: the account left its other computer's folder.
pub fn forget_last_active(api: &str, account: &str) {
    recents::clear_last_active(&crate::platform::data_dir(), api, account);
}

use po_client::cloud_access::catalog::{Item, RemoteFolder};
use po_client::{server_access::protocol::Capability, application::computers::Folder};

fn project_folder(device: &Device, folder: &Folder, host: String) -> RemoteFolder {
    let access = folder.access();
    RemoteFolder {
        device: device.id.clone(),
        host,
        folder: folder.id.clone(),
        writable: access.write,
        capabilities: access
            .capabilities()
            .into_iter()
            .filter_map(|c| serde_json::to_value(c).ok()?.as_str().map(str::to_owned))
            .collect(),
        online: device.online,
        paused: device.state != "active" || folder.state != "active" || !access.read,
    }
}
use po_client::{
    cloud_access::gateway::CloudGateway,
    application::computers::Device,
    server_access::connections::{ServerConnections, runtime},
};
use gpui::*;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// The way to the signed-in account's computers' ServerConnections for its cloud
/// computers (ADR-025 decision A): every new cloud computer runs a Host, so
/// its Agents are reached like any other computer's, whether or not Other
/// computers is offered. One pool per account; another account's
/// connections end when it changes.
struct AccountConnections {
    authority: String,
    hosts: Arc<ServerConnections>,
}
impl Global for AccountConnections {}

/// Stable across reconnects so a chat can remember the selected computer.
/// Live operations must also use `current`, which checks login instance and epoch.
pub(crate) fn saved_account_key(cx: &App) -> Option<String> {
    let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
    let key = serde_json::json!([binding.environment.api(), binding.user]);
    Some(
        blake3::hash(key.to_string().as_bytes())
            .to_hex()
            .to_string(),
    )
}

fn account_key(binding: &po_client::cloud_access::account::model::Binding) -> String {
    serde_json::json!([
        binding.environment.api(),
        binding.user,
        binding.instance,
        binding.epoch
    ])
    .to_string()
}

/// Use this for actions. Catalog refresh is asynchronous, so a previously
/// installed list can outlive the login that produced it.
pub fn current(cx: &App) -> Option<&DesktopComputerDirectory> {
    let catalog = read(cx)?;
    let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
    (!is_removed(&binding)
        && catalog.loaded()
        && catalog.authority.as_ref() == Some(&account_key(&binding)))
    .then_some(catalog)
}

/// A picker should distinguish an empty list from a catalog that cannot be read yet.
pub fn catalog_notice(cx: &App) -> Option<&'static str> {
    if crate::features::cloud::account::broker_and_binding(cx).is_none() {
        Some("native.billing.signComputer")
    } else if read(cx).is_some_and(|c| c.reading()) {
        Some("agent.computer.loading")
    } else if read(cx).is_some_and(|c| c.error()) {
        Some("hosts.access.network")
    } else {
        None
    }
}

/// The signed-in account's ServerConnections pool, or `None` when signed out.
pub fn account_connections(cx: &mut App) -> Option<Arc<ServerConnections>> {
    if crate::features::cloud::account::signing_in(cx) {
        return None;
    }
    let (broker, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
    let authority = account_key(&binding);
    if is_removed(&binding)
        || read(cx).is_some_and(|c| c.reauth && c.authority.as_ref() == Some(&authority))
    {
        return None;
    }
    if let Some(current) = cx.try_global::<AccountConnections>() {
        if current.authority == authority {
            return Some(current.hosts.clone());
        }
        current.hosts.close_all();
    }
    let hosts = ServerConnections::new(Arc::new(CloudGateway {
        broker,
        binding,
        cancel: Default::default(),
    }));
    cx.set_global(AccountConnections {
        authority,
        hosts: hosts.clone(),
    });
    Some(hosts)
}

/// Merge the local control socket and the owner catalog in one place.
/// Neither a missing sign-in nor a slow catalog blocks the local workspace.
pub fn discover(enabled: bool, retry: bool, cx: &mut App) {
    let catalog = global(cx);
    if catalog.read(cx).is_fixture() {
        return;
    }
    local_server(cx).update(cx, |link, cx| link.ensure_presence(enabled, cx));
    refresh_computers(enabled, retry, cx);
}

/// Settings may inspect or revoke registrations even with discovery off.
/// Reading the list alone must not announce a device or offer its home.
pub fn refresh_computers(enabled: bool, retry: bool, cx: &mut App) {
    if enabled && crate::features::cloud::account::signing_in(cx) {
        return;
    }
    let catalog = global(cx);
    if catalog.read(cx).is_fixture() {
        return;
    }
    let binding =
        crate::features::cloud::account::broker_and_binding(cx).map(|(_, binding)| binding);
    if let Some(pool) = cx.try_global::<AccountConnections>()
        && binding
            .as_ref()
            .is_none_or(|b| account_key(b) != pool.authority)
    {
        pool.hosts.close_all();
        cx.remove_global::<AccountConnections>();
    }
    let binding = binding.filter(|_| enabled);
    let local = read_link(cx)
        .map(|link| link.local_machine(binding.as_ref()))
        .unwrap_or_default();
    catalog.update(cx, |c, cx| {
        c.ensure(enabled, enabled, retry, cx);
        let mut local = local;
        if c.reauth {
            local = LocalMachine {
                device_id: local.device_id,
                ..Default::default()
            };
        }
        c.set_local(local, cx);
    });
}

use po_client::application::computers::{LocalMachine, MachineRegistry, PeerView};

/// `CATALOG_REFRESH_MS`: presence changes while the page is open.
pub const REFRESH: Duration = Duration::from_secs(30);

pub struct DesktopComputerDirectory {
    /// `[api, user, instance, generation]` of the session read for.
    authority: Option<String>,
    /// The access side for that session.
    hosts: Option<Arc<ServerConnections>>,
    registry: MachineRegistry,
    visibility: visibility::Visibility,
    reporting_pause: bool,
    loaded: bool,
    error: bool,
    reading: bool,
    epoch: u64,
    read_at: Option<Instant>,
    /// Captures: a fixed catalog stands in, whatever the account.
    fixture: bool,
    /// A change on its way (`pending`), and what failed of the last one
    /// (`actionError`) as its message key.
    pub pending: bool,
    pub reauth: bool,
    pub restart_required: bool,
    pub action_error: Option<&'static str>,
}

struct Service(Entity<DesktopComputerDirectory>);
impl Global for Service {}

pub fn global(cx: &mut App) -> Entity<DesktopComputerDirectory> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let catalog = cx.new(|_| DesktopComputerDirectory {
        authority: None,
        hosts: None,
        registry: MachineRegistry::default(),
        visibility: Default::default(),
        reporting_pause: false,
        loaded: false,
        error: false,
        reading: false,
        epoch: 0,
        read_at: None,
        fixture: false,
        pending: false,
        reauth: false,
        restart_required: false,
        action_error: None,
    });
    cx.set_global(Service(catalog.clone()));
    let agents = crate::features::cloud::agent_compute::store::global_computer_agents(cx);
    catalog.update(cx, |_, cx| {
        cx.observe(&agents, |catalog, agents, cx| {
            if catalog.authority.is_some() && !catalog.reauth {
                catalog.set_managed(agents.read(cx).linked_hosts(), cx);
            }
        })
        .detach();
    });
    catalog
}
pub fn read(cx: &App) -> Option<&DesktopComputerDirectory> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

/// Machine-level state until a verified home or explicitly chosen path opens.
pub fn machine_notice(device: &str, cx: &App) -> &'static str {
    let Some(catalog) = current(cx) else {
        return "hosts.folder.denied";
    };
    let Some(host) = catalog.other_device(device) else {
        return "hosts.folder.denied";
    };
    if host.paused() {
        "hosts.sharing.paused"
    } else if !catalog.reachable(host, cx) {
        "hosts.catalog.offline"
    } else if PeerView::new(host, false).paths.is_empty() {
        "hosts.paths.shareHere"
    } else {
        "hosts.paths.choose"
    }
}

impl DesktopComputerDirectory {
    /// Reads the catalog for the signed-in account while `enabled` and
    /// `visible`: once per session, again after [`REFRESH`], and at once on
    /// `retry`. Another account's connections end when it changes.
    pub fn ensure(&mut self, enabled: bool, visible: bool, retry: bool, cx: &mut Context<Self>) {
        if enabled && crate::features::cloud::account::signing_in(cx) {
            return;
        }
        let Some((broker, binding)) =
            crate::features::cloud::account::broker_and_binding(cx).filter(|_| enabled)
        else {
            if self.authority.take().is_some() {
                self.reset();
                cx.notify();
            }
            return;
        };
        let authority = account_key(&binding);
        if self.authority.as_ref() != Some(&authority) {
            self.reset();
            self.authority = Some(authority.clone());
            self.visibility = visibility::Visibility::load(
                &crate::platform::data_dir(),
                binding.environment.api(),
                &binding.user,
            );
            let agents = crate::features::cloud::agent_compute::store::global_computer_agents(cx);
            self.registry.set_managed(agents.read(cx).linked_hosts());
            self.hosts = Some(ServerConnections::new(Arc::new(CloudGateway {
                broker,
                binding: binding.clone(),
                cancel: Default::default(),
            })));
            cx.notify();
        }
        if !self.reauth && is_removed(&binding) {
            self.end_access(cx);
            return;
        }
        let stale = self.read_at.is_none_or(|at| at.elapsed() >= REFRESH);
        if self.reauth || !visible || self.reading || !(retry || stale) {
            return;
        }
        let Some(hosts) = self.hosts.clone() else {
            return;
        };
        self.reading = true;
        self.epoch += 1;
        let epoch = self.epoch;
        let task = cx
            .background_executor()
            .spawn(async move { runtime().block_on(hosts.catalog()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch
                    || s.authority.as_ref() != Some(&authority)
                    || !crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    return;
                }
                if is_removed(&binding) {
                    s.end_access(cx);
                    return;
                }
                s.reading = false;
                s.read_at = Some(Instant::now());
                s.loaded = true;
                match result {
                    Ok(devices) => {
                        if let Some(hosts) = &s.hosts {
                            for old in s.registry.peers() {
                                let current = devices.iter().find(|d| {
                                    d.id == old.id
                                        && d.registration() == old.registration()
                                        && s.registry.is_peer(d)
                                });
                                for folder in old.shared_paths() {
                                    if current.and_then(|d| d.resolve_folder(Some(&folder.id), Capability::Read))
                                        .is_none_or(|now| now.capabilities != folder.capabilities)
                                    {
                                        hosts.close(&folder.id);
                                    }
                                }
                            }
                        }
                        s.registry.replace_devices(devices);
                        for peer in s.registry.peers() {
                            if peer.id != peer.registration()
                                && s.visibility.hidden(peer.registration())
                                && s.visibility.set(&peer.id, true).is_ok()
                            {
                                let _ = s.visibility.set(peer.registration(), false);
                            }
                        }
                        s.error = false;
                        s.reconcile_pause(cx);
                    }
                    Err(error) if error.code == "computer_removed" => {
                        s.end_access(cx);
                        return;
                    }
                    // Keep what this account already answered.
                    Err(_) => s.error = true,
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn end_access(&mut self, cx: &mut Context<Self>) {
        if let Some(pool) = cx.try_global::<AccountConnections>()
            && self.authority.as_ref() == Some(&pool.authority)
        {
            pool.hosts.close_all();
            cx.remove_global::<AccountConnections>();
        }
        self.reset();
        self.reauth = true;
        cx.notify();
    }

    // The local Host has already stopped or resumed serving. Publish only
    // that fact, never take orders from the catalog. Retry on a later refresh.
    fn reconcile_pause(&mut self, cx: &mut Context<Self>) {
        if self.reporting_pause || self.fixture || self.reauth {
            return;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return;
        };
        let authority = account_key(&binding);
        let Some(link) = read_link(cx) else { return };
        let Some(status) = link.status.as_ref() else {
            return;
        };
        let Some(device) = self.this_registration() else {
            return;
        };
        let paused = status.paused;
        if self.authority.as_ref() != Some(&authority)
            || link.local_machine(Some(&binding)).current.as_deref() != Some(device.registration())
            || device.inbound_paused != Some(!paused)
        {
            return;
        }
        let target = device.registration().to_owned();
        self.reporting_pause = true;
        let task = cx.background_executor().spawn(async move {
            CloudGateway {
                broker,
                binding,
                cancel: Default::default(),
            }
            .report_pause(&target, paused)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.authority.as_ref() != Some(&authority) || s.reauth {
                    return;
                }
                s.reporting_pause = false;
                if result.is_ok() {
                    // Re-read even if the user toggled again during the request.
                    s.epoch += 1;
                    s.reading = false;
                    s.ensure(true, true, true, cx);
                } else if result.is_err_and(|e| e.code == "computer_removed") {
                    s.end_access(cx);
                }
            });
        })
        .detach();
    }

    fn reset(&mut self) {
        self.visibility = Default::default();
        self.reporting_pause = false;
        if let Some(hosts) = self.hosts.take() {
            hosts.close_all();
        }
        self.registry.clear_account();
        self.pending = false;
        self.reauth = false;
        self.restart_required = false;
        self.action_error = None;
        self.loaded = false;
        self.error = false;
        self.reading = false;
        self.read_at = None;
        self.epoch += 1;
    }
    /// The access side for the signed-in account, once read for it.
    /// Captures and tests: the catalog of `#homepage-computers-visual-smoke`.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn install_fixture(&mut self, catalog: &serde_json::Value, this_device: &str, cx: &App) {
        self.authority = crate::features::cloud::account::broker_and_binding(cx)
            .map(|(_, binding)| account_key(&binding));
        self.registry.replace_devices(
            po_client::application::computers::parse_catalog(catalog).unwrap_or_default(),
        );
        self.registry.observe_local(LocalMachine {
            current: Some(this_device.to_owned()),
            ..Default::default()
        });
        self.reading = false;
        self.error = false;
        self.epoch += 1;
        self.loaded = true;
        self.read_at = Some(Instant::now());
        self.fixture = true;
    }
    pub fn is_fixture(&self) -> bool {
        self.fixture
    }
    pub fn hosts(&self) -> Option<Arc<ServerConnections>> {
        self.hosts.clone()
    }
    #[cfg(test)]
    pub fn devices(&self) -> &[Device] {
        self.registry.devices()
    }
    pub fn loaded(&self) -> bool {
        self.loaded && !self.registry.local().resolving
    }
    pub fn reading(&self) -> bool {
        self.reading
    }
    pub fn sidebar_hidden(&self, device: &str) -> bool {
        self.visibility.hidden(device)
    }

    pub fn set_sidebar_hidden(&mut self, device: &str, hidden: bool, cx: &mut Context<Self>) {
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return;
        };
        if !self.loaded()
            || self.authority.as_ref() != Some(&account_key(&binding))
            || is_removed(&binding)
            || self
                .other_device(device)
                .is_none_or(|d| d.managed_by.is_some())
        {
            return;
        }
        self.action_error = self
            .visibility
            .set(device, hidden)
            .err()
            .map(|_| "hosts.settings.visibilityFailed");
        cx.notify();
    }

    /// Recheck the route and the sign-in even after a native confirmation.
    pub fn can_revoke(&self, device: &str, cx: &App) -> bool {
        self.revocation_scope(device, cx).is_some()
    }

    pub fn revocation_scope(
        &self,
        device: &str,
        cx: &App,
    ) -> Option<(String, uuid::Uuid, String, String)> {
        if !self.loaded() || self.error || self.other_device(device)?.managed_by.is_some() {
            return None;
        }
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        let authority = account_key(&binding);
        if is_removed(&binding) || self.authority.as_ref() != Some(&authority) {
            return None;
        }
        Some((
            authority,
            self.registry.local().device_id?,
            self.this_registration()?.registration().to_owned(),
            self.other_device(device)?.registration().to_owned(),
        ))
    }

    /// `host:revoke-device` after the owner's confirmation: the computer
    /// leaves the owner's computers and the catalog is read again.
    pub fn revoke_access(&mut self, device: String, cx: &mut Context<Self>) {
        let Some(hosts) = self
            .hosts
            .clone()
            .filter(|_| !self.pending && self.can_revoke(&device, cx))
        else {
            return;
        };
        self.pending = true;
        self.action_error = None;
        cx.notify();
        let scope = hosts.clone();
        let Some(peer) = self.other_device(&device) else {
            return;
        };
        let device = peer.id.clone();
        let registration = peer.registration().to_owned();
        let target = registration.clone();
        let task = cx
            .background_executor()
            .spawn(async move { runtime().block_on(hosts.revoke(&target)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if !s.hosts.as_ref().is_some_and(|h| Arc::ptr_eq(h, &scope)) {
                    return;
                }
                s.pending = false;
                match result {
                    Ok(()) => {
                        // Supersede any GET started before the removal. Even
                        // if the next read fails, an old row cannot return.
                        s.epoch += 1;
                        s.reading = false;
                        if s.other_device(&device)
                            .is_some_and(|d| d.registration() == registration)
                            && let Some(removed) = s.registry.remove_device(&device)
                        {
                            for folder in removed.folders {
                                scope.close(&folder.id);
                            }
                        }
                        s.ensure(true, true, true, cx);
                    }
                    Err(e) if e.code == "computer_removed" => s.end_access(cx),
                    Err(_) => s.action_error = Some("hosts.settings.revokeFailed"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// The last read failed (`hosts.catalog.unavailable`).
    pub fn error(&self) -> bool {
        self.error
    }
    pub fn registry(&self) -> &MachineRegistry {
        &self.registry
    }

    fn set_local(&mut self, local: LocalMachine, cx: &mut Context<Self>) {
        if self.registry.observe_local(local) {
            self.routes_changed(cx);
        }
    }

    fn set_managed(&mut self, links: HashSet<String>, cx: &mut Context<Self>) {
        if self.registry.set_managed(links) {
            self.routes_changed(cx);
        }
    }

    // An existing folder lease must not survive discovery of a local or VM alias.
    fn routes_changed(&self, cx: &mut Context<Self>) {
        if let Some(hosts) = &self.hosts {
            for device in self.registry.devices() {
                if !self.registry.is_peer(device) {
                    for path in &device.folders {
                        hosts.close(&path.id);
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn this_device(&self) -> Option<&str> {
        self.registry.local().current.as_deref()
    }

    pub fn this_registration(&self) -> Option<&Device> {
        self.registry.this_registration()
    }

    pub fn others(&self) -> impl Iterator<Item = &Device> {
        self.registry.peers()
    }
    pub fn offered_here(&self) -> Option<HashSet<String>> {
        let mine = self.this_registration()?;
        Some(mine.folders.iter().map(|f| f.id.clone()).collect())
    }
    /// The folders other computers offer, as Homepage entries, each
    /// computer's by name; `local` are this computer's own shared folders,
    /// which show as themselves.
    pub fn remote_items(&self, local: &HashSet<String>) -> Vec<Item> {
        let mut items = Vec::new();
        for device in self.others() {
            let mut folders: Vec<_> = device
                .folders
                .iter()
                .filter(|f| !local.contains(&f.id))
                .collect();
            folders.sort_by_key(|f| f.name.to_lowercase());
            items.extend(folders.into_iter().map(|folder| Item {
                id: format!("device-folder:{}", folder.id),
                label: device.path_label(folder),
                local_path: None,
                cloud_project: None,
                linked: None,
                actions: None,
                modified: None,
                cloud_organization: None,
                host_folder: None,
                remote: Some(project_folder(device, folder, self.device_label(device))),
            }));
        }
        items
    }
    /// A stale recent entry cannot authorize tools. A missing explicit folder
    /// never falls back to another workspace on the same machine.
    pub fn tools_target(&self, remote: &RemoteFolder) -> Option<Target> {
        let (current, _) = self.remote_folder_for(&remote.device, Some(&remote.folder))?;
        Some(Target {
            hosts: self.hosts()?,
            device: current.device,
            folder: current.folder,
            host: current.host,
            capabilities: current.capabilities,
        })
    }

    /// Remote paths belong to the peer, never to the local filesystem.
    pub fn path_hint(&self, device: &str, folder: &str) -> Option<String> {
        let (peer, grant) = self.resolve(device, Some(folder), Capability::Read)?;
        self.hosts.as_ref()?.display_path(&peer.id, &grant.id)
    }

    /// A more recent disconnect from the status feed vetoes a stale catalog.
    pub fn reachable(&self, device: &Device, cx: &App) -> bool {
        let disconnected = read_status_feed(cx)
            .and_then(|feed| feed.device(&device.id))
            .is_some_and(|state| !state.online);
        PeerView::new(device, disconnected).reachable()
    }

    pub fn machine_detail(&self, device: &Device, online: bool) -> String {
        use crate::localization::{t, tf};
        let os = match device.platform.as_str() {
            "win32" | "windows" => "Windows",
            "darwin" | "macos" => "macOS",
            "linux" => "Linux",
            _ => "",
        };
        let count = PeerView::new(device, false).paths.len();
        let scope = if !online {
            t("hosts.paths.offline").to_string()
        } else if count == 1 {
            t("hosts.paths.one").to_string()
        } else {
            tf("hosts.paths.many", &[("count", count.to_string().into())])
        };
        if os.is_empty() {
            scope
        } else {
            format!("{os} · {scope}")
        }
    }

    /// Two PCs can have the same OS hostname. Keep the name untouched on
    /// the wire and distinguish collisions consistently on all surfaces.
    pub fn device_label(&self, device: &Device) -> String {
        let name = if device.name.trim().is_empty() {
            crate::localization::t("hosts.settings.others")
        } else {
            &device.name
        };
        let mut width = 0;
        for other in self.others().filter(|d| {
            d.id != device.id && d.name.eq_ignore_ascii_case(&device.name)

        }) {
            let shared = device.id.bytes().rev().zip(other.id.bytes().rev())
                .take_while(|(a,b)| a == b).count();
            width = width.max((shared + 1).max(4));
        }
        if width == 0 {
            return name.to_owned();
        }
        let suffix = device.id.get(device.id.len().saturating_sub(width)..).unwrap_or(&device.id);
        format!("{name} · {suffix}")
    }

    pub fn other_device(&self, id: &str) -> Option<&Device> {
        self.registry.relay(id)
    }

    fn resolve(
        &self,
        device_id: &str,
        folder_id: Option<&str>,
        need: Capability,
    ) -> Option<(&Device, &Folder)> {
        self.registry.resolve_path(device_id, folder_id, need)
    }

    pub fn remote_agent_for(
        &self,
        device_id: &str,
        folder_id: Option<&str>,
    ) -> Option<(&Device, &Folder)> {
        self.resolve(device_id, folder_id, Capability::Agent)
    }

    pub fn remote_folder_for(
        &self,
        device_id: &str,
        folder_id: Option<&str>,
    ) -> Option<(RemoteFolder, String)> {
        let (device, folder) = self.resolve(device_id, folder_id, Capability::Read)?;
        Some((project_folder(device, folder, self.device_label(device)), device.path_label(folder)))
    }

    /// Tests: stand in an answer for the signed-in account.
    #[cfg(test)]
    pub fn install(&mut self, hosts: Arc<ServerConnections>, devices: Vec<Device>, cx: &mut Context<Self>) {
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx).unwrap();
        self.authority = Some(account_key(&binding));
        self.visibility = Default::default();
        self.hosts = Some(hosts);
        self.registry.replace_devices(devices);
        self.loaded = true;
        self.read_at = Some(Instant::now());
        cx.notify();
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_app/computers/mod.rs"]
mod integration_tests;
