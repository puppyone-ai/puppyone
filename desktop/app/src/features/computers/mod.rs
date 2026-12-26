//! GPUI subscription and native adapters for the shared ComputerDirectory.
//! The account's computers are visible independent of local sharing and
//! without opening a target connection. One connection pool per login.
mod agent_scope;
mod attachment;
pub(crate) use attachment::AttachmentRoot;
mod bootstrap;
mod computer_access;
mod recents;
mod server_connection;
mod server_process;
mod status_feed;
mod status_reporter;
mod tools;
mod visibility;
use po_client::cloud_access::devices::status::is_removed;
#[allow(unused_imports)]
pub use crate::agent::contract::session_status::HOST_VIRTUAL_WINDOW_ID;
#[allow(unused_imports)]
pub use status_feed::{ServerStatusFeed, global as server_status_feed, read as read_status_feed};
#[allow(unused_imports)]
pub use status_reporter::{
    LocalRemoteSessionInfo, LocalRemoteSessions, local_remote_sessions, request_status_snapshot,
    sync_status_reporter_account,
};
#[cfg(test)]
pub(crate) use bootstrap::adapt_installation_discovery_factory;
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
pub use computer_access::{
    SharedRow, connection_status, mention_alias, no_folders, permission_labels, presence,
    shared_rows,
};
pub use server_connection::{
    LocalServerConnection, LocalServerStatus, SharedFolder, global as local_server,
    read as read_link, start_at_login,
};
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
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// The way to the signed-in account's computers' ServerConnections for its cloud
/// computers (ADR-025 decision A): every new cloud computer runs a Server, so
/// its Agents are reached like any other computer's, whether or not Other
/// computers is offered. One pool per account; another account's
/// connections end when it changes.
struct AccountConnections {
    authority: String,
    servers: Arc<ServerConnections>,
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
    if !catalog.is_fixture() && !crate::features::flags::personal_computers_available(cx) {
        return None;
    }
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
    Some(pool_for(broker, binding, cx))
}

fn pool_for(
    broker: Arc<po_client::cloud_access::account::Broker>,
    binding: po_client::cloud_access::account::model::Binding,
    cx: &mut App,
) -> Arc<ServerConnections> {
    let authority = account_key(&binding);
    if let Some(current) = cx.try_global::<AccountConnections>() {
        if current.authority == authority {
            return current.servers.clone();
        }
        current.servers.close_all();
    }
    let servers = ServerConnections::new(Arc::new(CloudGateway {
        broker,
        binding,
        cancel: Default::default(),
    }));
    cx.set_global(AccountConnections {
        authority,
        servers: servers.clone(),
    });
    servers
}

/// Synchronize incoming connections and passive discovery independently.
/// Unread preferences cannot opt a user into sharing, even briefly.
pub fn discover(
    preferences: &Entity<crate::features::settings::PreferencesStore>,
    retry: bool,
    cx: &mut App,
) {
    let catalog = global(cx);
    if catalog.read(cx).is_fixture() {
        return;
    }
    let available = crate::features::flags::personal_computers_available(cx);
    let preferences = preferences.read(cx);
    let inbound = (preferences.loaded && preferences.error.is_none())
        .then_some(available && preferences.state.automatic_computer_access);
    local_server(cx).update(cx, |link, cx| match inbound {
        Some(enabled) => link.ensure_presence(enabled, cx),
        None => link.sync_account(cx),
    });
    refresh_computers(retry, cx);
}

/// Settings may inspect registrations with inbound connections disabled.
/// Reading the list alone must not announce a device or offer its home.
pub fn refresh_computers(retry: bool, cx: &mut App) {
    let enabled = crate::features::flags::personal_computers_available(cx);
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
        pool.servers.close_all();
        cx.remove_global::<AccountConnections>();
    }
    let binding = binding.filter(|_| enabled);
    let link = read_link(cx);
    let local = link
        .map(|link| link.local_machine(binding.as_ref()))
        .unwrap_or_default();
    let profile = link.and_then(LocalServerConnection::profile_root);
    catalog.update(cx, |c, cx| {
        c.profile = profile;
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

use po_client::application::computers::{
    LocalMachine, MachineRegistry, PeerView,
    directory::{ComputerDirectory, DirectoryFailure, read_inventory},
};

/// `CATALOG_REFRESH_MS`: presence changes while the page is open.
pub const REFRESH: Duration = Duration::from_secs(30);

pub struct DesktopComputerDirectory {
    /// `[api, user, instance, generation]` of the session read for.
    authority: Option<String>,
    /// The access side for that session.
    servers: Option<Arc<ServerConnections>>,
    directory: ComputerDirectory,
    profile: Option<PathBuf>,
    visibility: visibility::Visibility,
    reporting_pause: bool,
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
        servers: None,
        directory: ComputerDirectory::default(),
        profile: None,
        visibility: Default::default(),
        reporting_pause: false,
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
                catalog.set_managed(agents.read(cx).linked_computers(), cx);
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
            self.directory
                .set_managed(agents.read(cx).linked_computers());
            self.servers = Some(pool_for(broker, binding.clone(), cx));
            cx.notify();
        }
        if !self.reauth && is_removed(&binding) {
            self.end_access(cx);
            return;
        }
        let stale = self.read_at.is_none_or(|at| at.elapsed() >= REFRESH);
        if self.reauth || !visible || self.reading() || !(retry || stale) {
            return;
        }
        let Some(servers) = self.servers.clone() else {
            return;
        };
        let Some(ticket) = self.directory.begin() else {
            return;
        };
        // Passive discovery must not start IPC or create an identity. An
        // existing profile can still be recognized with inbound access off.
        let profile = self
            .profile
            .clone()
            .filter(|_| self.registry().local().device_id.is_none());
        let task = cx.background_executor().spawn(async move {
            let profile_id =
                profile.and_then(|root| crate::platform::paths::existing_server_machine(&root));
            let result = runtime()
                .block_on(read_inventory(&servers))
                .map_err(DirectoryFailure::from);
            (profile_id, result)
        });
        cx.spawn(async move |this, cx| {
            let (profile_id, result) = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.authority.as_ref() != Some(&authority)
                    || !crate::features::cloud::account::binding_is_current(cx, &binding)
                {
                    return;
                }
                if is_removed(&binding) {
                    s.end_access(cx);
                    return;
                }
                let Some(pool) = &s.servers else { return };
                let Some(again) = s.directory.finish_connected(ticket, result, pool) else {
                    return;
                };
                s.read_at = Some(Instant::now());
                if s.directory.failure.is_some_and(DirectoryFailure::retired) {
                    s.end_access(cx);
                    return;
                }
                if let Some(id) = profile_id
                    && s.registry().local().device_id.is_none()
                {
                    let mut local = s.registry().local().clone();
                    local.device_id = Some(id);
                    s.set_local(local, cx);
                }
                if s.directory.failure.is_none() {
                    for peer in s.directory.registry().peers() {
                        if peer.id != peer.registration()
                            && s.visibility.hidden(peer.registration())
                            && s.visibility.set(&peer.id, true).is_ok()
                        {
                            let _ = s.visibility.set(peer.registration(), false);
                        }
                    }
                    s.reconcile_pause(cx);
                }
                if again {
                    s.ensure(true, true, true, cx);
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
            pool.servers.close_all();
            cx.remove_global::<AccountConnections>();
        }
        self.reset();
        self.reauth = true;
        cx.notify();
    }

    // The local Server has already stopped or resumed serving. Publish only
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
                    s.directory.cancel_read();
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
        if let Some(servers) = self.servers.take() {
            servers.close_all();
        }
        self.directory.reset();
        self.pending = false;
        self.reauth = false;
        self.restart_required = false;
        self.action_error = None;
        self.read_at = None;
    }
    /// The access side for the signed-in account, once read for it.
    /// Captures and tests: the catalog of `#homepage-computers-visual-smoke`.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn install_fixture(&mut self, catalog: &serde_json::Value, this_device: &str, cx: &App) {
        self.authority = crate::features::cloud::account::broker_and_binding(cx)
            .map(|(_, binding)| account_key(&binding));
        self.replace_for_test(
            po_client::application::computers::parse_catalog(catalog).unwrap_or_default(),
        );
        self.directory.observe_local(LocalMachine {
            current: Some(this_device.to_owned()),
            ..Default::default()
        });
        self.read_at = Some(Instant::now());
        self.fixture = true;
    }
    pub fn is_fixture(&self) -> bool {
        self.fixture
    }
    pub fn servers(&self) -> Option<Arc<ServerConnections>> {
        self.servers.clone()
    }
    #[cfg(test)]
    pub fn devices(&self) -> &[Device] {
        self.registry().devices()
    }
    pub fn loaded(&self) -> bool {
        self.directory.loaded && self.registry().can_list_peers()
    }
    pub fn reading(&self) -> bool {
        self.directory.reading()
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
        if !self.loaded() || self.error() || self.other_device(device)?.managed_by.is_some() {
            return None;
        }
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        let authority = account_key(&binding);
        if is_removed(&binding) || self.authority.as_ref() != Some(&authority) {
            return None;
        }
        Some((
            authority,
            self.registry().local().device_id?,
            self.this_registration()?.registration().to_owned(),
            self.other_device(device)?.registration().to_owned(),
        ))
    }

    /// `host:revoke-device` after the owner's confirmation: the computer
    /// leaves the owner's computers and the catalog is read again.
    pub fn revoke_access(&mut self, device: String, cx: &mut Context<Self>) {
        let Some(servers) = self
            .servers
            .clone()
            .filter(|_| !self.pending && self.can_revoke(&device, cx))
        else {
            return;
        };
        self.pending = true;
        self.action_error = None;
        cx.notify();
        let scope = servers.clone();
        let Some(peer) = self.other_device(&device) else {
            return;
        };
        let device = peer.id.clone();
        let registration = peer.registration().to_owned();
        let target = registration.clone();
        let task = cx
            .background_executor()
            .spawn(async move { runtime().block_on(servers.revoke(&target)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if !s.servers.as_ref().is_some_and(|h| Arc::ptr_eq(h, &scope)) {
                    return;
                }
                s.pending = false;
                match result {
                    Ok(()) => {
                        // Supersede any GET started before the removal. Even
                        // if the next read fails, an old row cannot return.
                        s.directory.cancel_read();
                        if s.other_device(&device)
                            .is_some_and(|d| d.registration() == registration)
                            && let Some(removed) = s.directory.remove(&device)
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
        self.directory.failure.is_some()
    }
    pub fn registry(&self) -> &MachineRegistry {
        self.directory.registry()
    }

    fn set_local(&mut self, local: LocalMachine, cx: &mut Context<Self>) {
        if self.directory.observe_local(local) {
            self.routes_changed(cx);
        }
    }

    fn set_managed(&mut self, links: HashSet<String>, cx: &mut Context<Self>) {
        if self.directory.set_managed(links) {
            self.routes_changed(cx);
        }
    }

    // An existing folder lease must not survive discovery of a local or VM alias.
    fn routes_changed(&self, cx: &mut Context<Self>) {
        if let Some(servers) = &self.servers {
            for device in self.registry().devices() {
                if !self.registry().is_peer(device) {
                    for path in &device.folders {
                        servers.close(&path.id);
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn this_device(&self) -> Option<&str> {
        self.registry().local().current.as_deref()
    }

    pub fn this_registration(&self) -> Option<&Device> {
        self.registry().this_registration()
    }

    pub fn others(&self) -> impl Iterator<Item = &Device> {
        self.registry().peers()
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
                shared_folder_id: None,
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
            servers: self.servers()?,
            device: current.device,
            folder: current.folder,
            host: current.host,
            capabilities: current.capabilities,
        })
    }

    /// Remote paths belong to the peer, never to the local filesystem.
    pub fn path_hint(&self, device: &str, folder: &str) -> Option<String> {
        let (peer, grant) = self.resolve(device, Some(folder), Capability::Read)?;
        self.servers.as_ref()?.display_path(&peer.id, &grant.id)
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
        for other in self
            .others()
            .filter(|d| d.id != device.id && d.name.eq_ignore_ascii_case(&device.name))
        {
            let shared = device
                .id
                .bytes()
                .rev()
                .zip(other.id.bytes().rev())
                .take_while(|(a, b)| a == b)
                .count();
            width = width.max((shared + 1).max(4));
        }
        if width == 0 {
            return name.to_owned();
        }
        let suffix = device
            .id
            .get(device.id.len().saturating_sub(width)..)
            .unwrap_or(&device.id);
        format!("{name} · {suffix}")
    }

    pub fn other_device(&self, id: &str) -> Option<&Device> {
        self.registry().relay(id)
    }

    fn resolve(
        &self,
        device_id: &str,
        folder_id: Option<&str>,
        need: Capability,
    ) -> Option<(&Device, &Folder)> {
        self.registry().resolve_path(device_id, folder_id, need)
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
        Some((
            project_folder(device, folder, self.device_label(device)),
            device.path_label(folder),
        ))
    }

    #[cfg(any(test, feature = "dev-capture"))]
    fn replace_for_test(&mut self, devices: Vec<Device>) {
        self.directory.cancel_read();
        let ticket = self.directory.begin().expect("active test account");
        self.directory
            .finish(ticket, Ok(devices))
            .expect("current fixture");
    }

    /// Tests: stand in an answer for the signed-in account.
    #[cfg(test)]
    pub fn install(
        &mut self,
        servers: Arc<ServerConnections>,
        devices: Vec<Device>,
        cx: &mut Context<Self>,
    ) {
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx).unwrap();
        self.authority = Some(account_key(&binding));
        self.visibility = Default::default();
        self.servers = Some(servers);
        self.replace_for_test(devices);
        self.read_at = Some(Instant::now());
        cx.notify();
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_app/computers/mod.rs"]
mod integration_tests;
