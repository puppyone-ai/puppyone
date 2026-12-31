//! Puppy Two's session store: the one owner of every session (Agent conversation or terminal) the
//! left sidebar lists. It keeps how the user arranged them (machine → Space
//! → card → sessions, saved), which tab runs each session and how each one
//! stands ([`State`]), what finished unseen, and the card shown on the
//! right. The sidebar and the panes only read it and send it commands; the
//! window's global tab container only lays out and runs what it is given.
//!
//! A session binds to the tab running it; a saved conversation without one sleeps
//! and reopens when its card is shown. When a tab goes, the session's kind
//! says what that means: a terminal (a process) or a conversation never sent goes
//! with it, a conversation that ran sleeps. A tab the store did not open joins the
//! card shown (or a card of its own). A new conversation is listed only once its
//! first message goes out (or its Agent starts in a terminal): until then
//! its card is the composer on the main canvas, and there is at most one.
mod appearance_sync;
mod arrangement;
mod context;
mod remote_access;
pub(in crate::app) use remote_access::RemoteAccess;

pub(in crate::app) enum ChatNotice {
    Status(&'static str),
    Offline {
        platform: String,
        name: String,
    },
    Connection {
        platform: String,
        name: String,
        reason: String,
        generation: u64,
    },
}
mod library;
mod local_directory;
mod persistence;
mod projects;
mod remote_history;
mod rename;
pub(in crate::app) use projects::ProjectView;
mod state;

pub(in crate::app) use arrangement::Arrangement;
pub(in crate::app) use library::{
    CARD_SESSIONS, Card, CardPlacement, Library, Machine, Place, Session, SessionGroup,
};
pub(in crate::app) use state::{AgentState, Mark, State};

/// Metadata about a started pane currently being dragged from [`AgentBench`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct PaneDragSource {
    pub session_id: String,
    pub card_id: String,
    pub machine: Machine,
    /// `true` when the pane shares its current card with at least one other session.
    pub shared: bool,
}

/// Semantic drop intent when a pane dragged by its header grip lands in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum PaneDrop {
    /// Merge/combine the dragged session into existing card `card_id`.
    CombineInto { card_id: String },
    /// Extract the dragged session into its own standalone card (or reposition
    /// it if already standalone) inside `place` (defaults to the session's own
    /// machine loose list when `None`) at `placement`.
    Standalone {
        place: Option<Place>,
        placement: CardPlacement,
    },
}

use super::agent_bench::AgentBenchLauncher;
use crate::{
    features::agent_bench::{
        AgentBench, AgentBenchEvent, Edge, GlobalTab, Id, ItemKind, PendingCard, RetainedItem,
        SHELL_MARK,
    },
    platform::ui_state_store::{self, ResultEvent},
    wake::Wake,
};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

use po_client::application::computers::WorkspaceTarget;

/// The same thread ID on a different machine or in another folder is unrelated.
type RemoteSessionKey = (String, String, String);

fn remote_key(session: &Session) -> Option<RemoteSessionKey> {
    Some((
        session.remote_device.as_deref()?.to_lowercase(),
        session.remote_folder.as_deref()?.to_lowercase(),
        session.thread_id()?.to_owned(),
    ))
}

/// What the store tells the window.
pub(in crate::app) enum SessionsEvent {
    RetryRemote {
        generation: u64,
    },
    /// A card came to the front; the window's files/ContextDrawer follow the
    /// Machine (and local folder) of the focused session.
    Activated {
        generation: u64,
    },
    /// Unlike activation, an accepted local prompt reveals its preview.
    LocalSubmitted {
        session: String,
    },
}

/// A sleeping Cloud Card clicked while its Cloud Machine was still `Cold` or
/// `Connecting` in `MachinePool`; wakes deterministically once `Live` as long
/// as `generation` matches the latest user navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingCloudCard {
    project_id: String,
    card_id: String,
    focus: Option<String>,
    generation: u64,
}

/// The tab running a session, and how the session stands there.
#[derive(Clone, Debug)]
struct Live {
    tab: Id,
    /// The tab as last seen (`None` until the workbench first reports it).
    seen: Option<GlobalTab>,
    state: State,
}
impl Live {
    fn new(tab: Id, state: State) -> Self {
        Self {
            tab,
            seen: None,
            state,
        }
    }
}

pub(in crate::app) struct Sessions {
    workbench: Entity<AgentBench>,
    launcher: Entity<AgentBenchLauncher>,
    library: Library,
    // Keep the library and running sessions intact. Only its UI projection
    // and activation are scoped to this login and its current organization.
    visible_cloud: Option<HashSet<String>>,
    organization: Option<(String, String)>,
    directory: local_directory::LocalDirectory,
    projects: HashMap<Machine, projects::ProjectView>,
    renaming: HashSet<String>,
    rename_issue: Option<(Machine, String)>,
    remote_history: Option<remote_history::RemoteHistory>,
    remote_open: Option<remote_access::RemoteOpen>,
    denied_directories: HashMap<Machine, HashSet<String>>,
    /// The saved library has been read (nothing is saved before).
    loaded: bool,
    /// The automatic blank tab must not navigate to the OS home directory
    /// while the window is resolving its launch folder.
    pub(super) waiting_for_launch: bool,
    saved: Option<blake3::Hash>,
    wake: Wake,
    store_tx: mpsc::SyncSender<ResultEvent>,
    store_rx: mpsc::Receiver<ResultEvent>,
    /// Session → the tab running it.
    live: HashMap<String, Live>,
    /// Sessions that finished while their card was not shown.
    unread: HashSet<String>,
    /// Sessions by when their card was last shown, the latest last.
    recent: Vec<String>,
    /// Card mounted in the persistent workbench, including when its native
    /// slot is detached. UI and actions always use shown() instead.
    mounted_card: Option<String>,
    /// A retained tab behind the Home wall is not being read.
    chat_hidden: bool,
    /// Each card's focused session, to focus it again.
    focus: HashMap<String, String>,
    /// A sleeping Cloud Card clicked while its Cloud Machine was still Cold or
    /// Connecting in `MachinePool`; automatically wakes once `Live`.
    pending_cloud_card: Option<PendingCloudCard>,
    navigation: context::WorkspaceStore,
    /// Latest status for the original device, folder and thread.
    remote_states: HashMap<RemoteSessionKey, state::RemoteObservation>,
    retired_remote: HashMap<RemoteSessionKey, (u64, u64)>,
    /// Unread markers for remote sessions (`Finished` while not shown).
    remote_unread: HashSet<RemoteSessionKey>,
    /// Cloud Machine looks being saved in the cloud, and their retry clock.
    appearance_outbox: appearance_sync::AppearanceOutbox,
    /// Dev captures: sessions shown as running, waiting or unread.
    #[cfg(any(test, feature = "dev-capture"))]
    lab: HashMap<String, Mark>,
}
impl EventEmitter<SessionsEvent> for Sessions {}

impl Sessions {
    pub fn new(
        workbench: Entity<AgentBench>,
        launcher: Entity<AgentBenchLauncher>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, rx) = Wake::channel();
        let (store_tx, store_rx) = mpsc::sync_channel(16);
        cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this
                    .update_in(cx, |s, window, cx| s.store_results(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let cloud_catalog = crate::features::cloud::global_catalog(cx);
        let memberships = crate::features::cloud::global_machines(cx);
        cx.observe_in(&memberships, window, |s, _, window, cx| {
            s.sync_organization(window, cx)
        })
        .detach();
        cx.defer_in(window, |s, window, cx| s.sync_organization(window, cx));
        cx.observe_in(&cloud_catalog, window, |s, catalog, window, cx| {
            s.sync_organization(window, cx);
            let entries = catalog.read(cx).projects().to_vec();
            if !entries.is_empty() {
                s.sync_cloud_appearances(&entries, cx);
            }
        })
        .detach();
        cx.observe(&workbench, |s, _, cx| s.refresh(cx)).detach();
        cx.observe_in(&launcher, window, |s, _, window, cx| {
            s.on_launcher_changed(window, cx)
        })
        .detach();
        cx.subscribe_in(&workbench, window, |s, _, event, window, cx| {
            s.workbench_event(event, window, cx)
        })
        .detach();
        let directory = crate::features::computers::global(cx);
        cx.observe(&directory, |s, _, cx| s.upgrade_remote_addresses(cx))
            .detach();
        let server_status_feed = crate::features::computers::server_status_feed(cx);
        cx.observe(&server_status_feed, |s, _, cx| {
            s.on_remote_status_feed_changed(cx)
        })
        .detach();
        let local_remote = crate::features::computers::local_remote_sessions(cx);
        cx.observe(&local_remote, |s, _, cx| {
            s.on_local_remote_sessions_changed(cx)
        })
        .detach();
        // Tests never read or write the user's saved library.
        if cfg!(test) {
            cx.defer_in(window, |s, window, cx| {
                s.loaded = true;
                let catalog_entries = crate::features::cloud::global_catalog(cx)
                    .read(cx)
                    .projects()
                    .to_vec();
                if !catalog_entries.is_empty() {
                    s.sync_cloud_appearances(&catalog_entries, cx);
                }
                s.refresh(cx);
                s.ensure_started(window, cx);
            });
        } else {
            ui_state_store::load(store_key(), store_tx.clone(), wake.clone());
        }
        Self {
            workbench,
            launcher,
            library: Library::default(),
            visible_cloud: None,
            organization: None,
            directory: Default::default(),
            projects: HashMap::new(),
            renaming: HashSet::new(),
            rename_issue: None,
            remote_history: None,
            remote_open: None,
            denied_directories: HashMap::new(),
            loaded: false,
            waiting_for_launch: false,
            saved: None,
            wake,
            store_tx,
            store_rx,
            live: HashMap::new(),
            unread: HashSet::new(),
            recent: Vec::new(),
            mounted_card: None,
            chat_hidden: false,
            focus: HashMap::new(),
            pending_cloud_card: None,
            navigation: Default::default(),
            remote_states: HashMap::new(),
            retired_remote: HashMap::new(),
            remote_unread: HashSet::new(),
            appearance_outbox: Default::default(),
            #[cfg(any(test, feature = "dev-capture"))]
            lab: HashMap::new(),
        }
    }

    fn sync_organization(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::features::cloud;
        let catalog = cloud::global_catalog(cx);
        let memberships = cloud::current_memberships(cx);
        let organization = memberships.and_then(|m| {
            Some((
                m.authority()?.to_owned(),
                m.active_organization()?.id.clone(),
            ))
        });
        let catalog = catalog.read(cx);
        let next: HashSet<_> = catalog
            .visible_projects(cx)
            .into_iter()
            .map(|e| e.id)
            .chain(
                catalog
                    .visible_creation(cx)
                    .and_then(|m| m.project_id.clone()),
            )
            .collect();
        let changed = self.organization != organization;
        let enforce = self.visible_cloud.is_some()
            || memberships.is_some()
            || cloud::account::broker_and_binding(cx).is_some();
        if !enforce {
            return;
        }
        if !changed && self.visible_cloud.as_ref() == Some(&next) {
            return;
        }
        self.organization = organization;
        self.visible_cloud = Some(next);
        // Switching organizations changes focus, never the lifecycle or owner
        // of a computer. Avoid opening or waking a machine in the new org.
        if (changed || catalog.fresh)
            && (!self.machine_visible(&self.active_machine())
                || self
                    .pending_cloud_card
                    .as_ref()
                    .is_some_and(|p| !self.cloud_visible(&p.project_id)))
        {
            self.open_session_on(Machine::Local, None, true, window, cx);
        }
        cx.notify();
    }

    fn cloud_visible(&self, project: &str) -> bool {
        // The computers of a capture belong to no account.
        #[cfg(feature = "dev-capture")]
        if project.starts_with("lab-") {
            return true;
        }
        self.visible_cloud
            .as_ref()
            .is_none_or(|ids| ids.contains(project))
    }

    pub(in crate::app) fn machine_visible(&self, machine: &Machine) -> bool {
        match machine {
            Machine::Cloud(id) => self.cloud_visible(id),
            Machine::Local | Machine::Remote(_) => true,
        }
    }

    fn forget_remote_threads(&mut self, revoked: impl Fn(&str) -> bool) -> bool {
        let devices: HashSet<_> = self
            .library
            .cards
            .iter()
            .filter_map(|c| match &c.machine {
                Machine::Remote(id) if revoked(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        self.projects
            .retain(|machine, _| !machine.remote_id().is_some_and(&revoked));
        self.denied_directories
            .retain(|machine, _| !machine.remote_id().is_some_and(&revoked));
        if self
            .remote_history
            .as_ref()
            .is_some_and(|h| revoked(h.device()))
        {
            self.remote_history = None;
        }
        let groups_before = self.library.spaces.len();
        self.library
            .spaces
            .retain(|g| !g.machine.remote_id().is_some_and(&revoked));
        let before = self.library.dismissed_remote.len();
        self.library
            .dismissed_remote
            .retain(|(device, _)| !revoked(device));
        let mut changed = before != self.library.dismissed_remote.len()
            || groups_before != self.library.spaces.len();
        for id in devices {
            for sid in self.library.remove_remote_threads(&id, |_, _| true) {
                self.unread.remove(&sid);
                self.recent.retain(|r| r != &sid);
                changed = true;
            }
        }
        changed
    }

    // The library and account catalog can finish loading in either order.
    fn upgrade_remote_addresses(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = crate::features::computers::current(cx).filter(|c| !c.error()) else {
            return;
        };
        let mut changed = false;
        for peer in catalog.others().filter(|d| d.id != d.registration()) {
            changed |= self
                .library
                .upgrade_remote_address(peer.registration(), &peer.id);
            changed |= self
                .navigation
                .upgrade_remote_address(peer.registration(), &peer.id);
        }
        if changed {
            self.persist();
            cx.notify();
        }
    }

    /// Reconciles remote computers' P3 coarse session statuses into `Library`
    /// under `Machine::Remote(device_id)` without ever stealing focus.
    fn on_remote_status_feed_changed(&mut self, cx: &mut Context<Self>) {
        let Some(feed) = crate::features::computers::read_status_feed(cx) else {
            return;
        };
        let store = feed.store();
        let mut next_states = HashMap::new();
        let mut next_unread = HashSet::new();
        let mut changed = false;
        let mut active_devices = HashSet::new();
        let directory = crate::features::computers::current(cx);
        for (address, dev) in store.devices() {
            let dev_id = directory
                .and_then(|c| c.other_device(address))
                .map_or(address.as_str(), |d| d.id.as_str());
            active_devices.insert(dev_id.to_lowercase());
            let entries: Vec<_> = dev.sessions.values().cloned().collect();
            for entry in &entries {
                let key = (
                    dev_id.to_lowercase(),
                    entry.folder_id.to_lowercase(),
                    entry.session_id.clone(),
                );
                next_states.insert(
                    key.clone(),
                    state::RemoteObservation {
                        version: (entry.generation, entry.revision),
                        state: entry.state,
                    },
                );
                if store.is_unread(address, &entry.session_id) {
                    next_unread.insert(key);
                }
            }
            let (dev_changed, removed_ids) =
                self.library
                    .reconcile_remote_server_sessions(dev_id, &entries, |id| {
                        !dev.inventory_loaded || self.live.contains_key(id)
                    });
            changed |= dev_changed;
            for sid in removed_ids {
                self.unread.remove(&sid);
                self.recent.retain(|r| r != &sid);
            }
        }
        // A focus change, reconnect or partially loaded feed can have no devices.
        // Only the authorized machine catalog can confirm a device was removed.
        if let Some(catalog) = crate::features::computers::current(cx).filter(|c| !c.error()) {
            changed |= self.forget_remote_threads(|id| {
                !active_devices.contains(&id.to_lowercase()) && catalog.other_device(id).is_none()
            });
        }
        self.retired_remote
            .retain(|key, _| next_states.contains_key(key) || !active_devices.contains(&key.0));
        let states_changed = self.remote_states != next_states || self.remote_unread != next_unread;
        self.remote_states = next_states;
        self.remote_unread = next_unread;
        if changed {
            self.persist();
        }
        if changed || states_changed {
            cx.notify();
        }
    }

    /// Discover work on this Server via its peer channel without stealing focus.
    fn on_local_remote_sessions_changed(&mut self, cx: &mut Context<Self>) {
        let sessions = crate::features::computers::local_remote_sessions(cx)
            .read(cx)
            .sessions()
            .iter()
            .filter(|info| {
                !self
                    .directory
                    .dismissed(&info.workspace_root, &info.session_id)
            })
            .cloned()
            .collect::<Vec<_>>();
        if self.library.reconcile_local_server_sessions(&sessions) {
            self.persist();
            cx.notify();
        }
    }

    // ------------------------------------------------------------ saved state

    fn store_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(event) = self.store_rx.try_recv() {
            match event {
                ResultEvent::Loaded(_, result) if !self.loaded => {
                    self.loaded = true;
                    match result {
                        Ok(Some(saved)) => {
                            if let Some(mut saved) = persistence::read_library(saved) {
                                // Cards made before the saved ones arrived
                                // stay on top.
                                for card in
                                    std::mem::take(&mut self.library.cards).into_iter().rev()
                                {
                                    saved.insert_first(card);
                                }
                                self.library = saved;
                                let deduped = self.library.deduplicate_threads();
                                self.launcher.update(cx, |_, cx| cx.notify());
                                self.backfill_local_timestamps(cx);
                                if deduped {
                                    self.persist();
                                }
                            }
                        }
                        // The first run brings in the app's earlier conversations.
                        Ok(None) => self.import_earlier_sessions(cx),
                        Err(_) => {}
                    }
                    let catalog_entries = crate::features::cloud::global_catalog(cx)
                        .read(cx)
                        .projects()
                        .to_vec();
                    if !catalog_entries.is_empty() {
                        self.sync_cloud_appearances(&catalog_entries, cx);
                    }
                    self.start_directory(cx);
                    self.import_titles(&Machine::Local, cx);
                    self.upgrade_remote_addresses(cx);
                    self.refresh(cx);
                    self.ensure_started(window, cx);
                }
                ResultEvent::Saved(_, Err(error)) => {
                    po_platform::diagnosticln!("Sidebar library not saved: {error}");
                }
                _ => {}
            }
        }
    }

    /// Backfills missing `updated_at_ms` on already-saved local sessions from
    /// `agent-runtime/conversations.json` off the main thread so existing local
    /// chats display their real relative time / date immediately.
    fn backfill_local_timestamps(&mut self, cx: &mut Context<Self>) {
        let needs_backfill = self.library.cards.iter().any(|card| {
            card.machine == Machine::Local
                && card
                    .sessions
                    .iter()
                    .any(|s| !s.is_draft() && s.updated_at_ms.is_none() && s.thread_id().is_some())
        });
        if !needs_backfill {
            return;
        }
        let path = crate::platform::data_dir().join("agent-runtime/conversations.json");
        let read = cx.background_executor().spawn(async move {
            let bytes = std::fs::read(path).ok()?;
            Some(persistence::read_conversation_timestamps_bytes(&bytes))
        });
        cx.spawn(async move |this, cx| {
            let Some(timestamps) = read.await else {
                return;
            };
            if timestamps.is_empty() {
                return;
            }
            let _ = this.update(cx, |s, cx| {
                let mut changed = false;
                for card in &mut s.library.cards {
                    if card.machine != Machine::Local {
                        continue;
                    }
                    for session in &mut card.sessions {
                        if session.updated_at_ms.is_none()
                            && let Some(thread) = session.thread_id()
                            && let Some(&at) = timestamps.get(thread)
                        {
                            session.updated_at_ms = Some(at);
                            changed = true;
                        }
                    }
                }
                if changed {
                    s.persist();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads the app's earlier conversations off the main thread; they join
    /// the loose cards below anything made since.
    fn import_earlier_sessions(&mut self, cx: &mut Context<Self>) {
        let path = crate::platform::data_dir().join("agent-runtime/conversations.json");
        let home = crate::platform::paths::home_dir();
        let read = cx.background_executor().spawn(async move {
            let bytes = std::fs::read(path).ok()?;
            persistence::import_conversations_bytes(&bytes, &home)
        });
        cx.spawn(async move |this, cx| {
            let Some(earlier) = read.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                s.library.cards.extend(earlier);
                s.persist();
                cx.notify();
            });
        })
        .detach();
    }

    fn persist(&mut self) {
        if !self.loaded || cfg!(test) {
            return;
        }
        self.directory.capture(&self.library);
        for (machine, view) in &mut self.projects {
            view.capture(machine, &self.library);
        }
        let Some(value) = persistence::to_saved(&self.library) else {
            return;
        };
        let hash = blake3::hash(value.to_string().as_bytes());
        if self.saved != Some(hash)
            && ui_state_store::save(store_key(), value, self.store_tx.clone(), self.wake.clone())
        {
            self.saved = Some(hash);
        }
    }

    /// The initial draft needs both the library and the launch result. Either
    /// can arrive first; an explicit selection made meanwhile wins.
    pub(super) fn launch_settled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.waiting_for_launch = false;
        if self.loaded {
            self.ensure_started(window, cx);
        }
    }

    /// An empty Agent-view window starts on a new conversation (unless showing a hosted Cloud Project
    /// or waiting on a clicked historical Cloud Card to finish connecting).
    pub(in crate::app) fn ensure_started(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting_for_launch
            || matches!(self.context().machine(), Machine::Remote(_))
            || self.has_pending_card()
            || self.launcher.read(cx).is_cloud_target()
        {
            return;
        }
        let workbench = self.workbench.read(cx);
        if workbench.is_global_tabs() && workbench.global_tabs(cx).is_empty() {
            self.new_session(None, window, cx);
        }
    }

    // ------------------------------------------------------------- reading

    /// The saved chats have been read. Before that an empty list says nothing.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// How the user arranged the sessions.
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Whether a hosted Cloud Machine is currently active (live or silently
    /// connecting) on the focused tab/composer in this window.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn hosted_open(&self, cx: &App) -> bool {
        self.launcher.read(cx).is_cloud_target()
    }

    /// The hosted Cloud Machine id currently active (or silently connecting) in
    /// this window, if any.
    pub fn hosted_project(&self, cx: &App) -> Option<String> {
        self.launcher.read(cx).effective_cloud_project()
    }

    /// Whether `project_id` has a live warm Hub in `MachinePool`.
    pub fn is_cloud_live(&self, project_id: &str, cx: &App) -> bool {
        self.launcher.read(cx).is_cloud_live(project_id)
    }

    /// Per-machine connection FSM state for `project_id` in `MachinePool`.
    pub fn cloud_state(
        &self,
        project_id: &str,
        cx: &App,
    ) -> super::agent_bench::CloudConnectionState {
        self.launcher.read(cx).cloud_state(project_id)
    }

    /// Whether `project_id` lives on a shared Team Cloud Computer (as opposed
    /// to a Personal Cloud Computer).
    pub fn is_team_cloud(&self, project_id: &str, cx: &App) -> bool {
        self.launcher.read(cx).is_team_cloud_project(project_id, cx)
    }

    /// Signed-in Cloud user id recorded on the warm Hub for `project_id`.
    pub fn current_cloud_user(&self, project_id: &str, cx: &App) -> Option<String> {
        self.launcher.read(cx).current_cloud_user(project_id)
    }

    /// Reconciles live Cloud Computer Server sessions into `Library`
    /// and wakes any sleeping Cloud Card waiting for its Machine to become `Live`.
    fn on_launcher_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Sync live workbench tabs first so any newly assigned server thread_id
        // is already recorded in `self.library` before reconciling Server chats.
        self.refresh(cx);
        let mut changed = false;
        let computer_chats = self.launcher.read(cx).all_cloud_computer_chats(cx);
        for (project_id, chats) in computer_chats {
            if self.is_cloud_live(&project_id, cx) {
                self.import_titles(&Machine::cloud(&project_id), cx);
            }
            changed |= self
                .library
                .reconcile_cloud_computer_chats(&project_id, &chats);
        }
        if changed {
            self.persist();
        }
        if let Some(pending) = self.pending_cloud_card.clone() {
            if !self.context().is_current(pending.generation) {
                self.pending_cloud_card = None;
            } else if self
                .launcher
                .read(cx)
                .has_cloud_chat_plane(&pending.project_id)
            {
                self.pending_cloud_card = None;
                self.show_card(&pending.card_id, pending.focus, window, cx);
                return;
            } else {
                // Keep the main-canvas pending view refreshed (e.g. Connecting -> Failed).
                self.workbench.update(cx, |_, cx| cx.notify());
            }
        }
        cx.notify();
    }

    /// Whether a clicked historical Cloud Card is currently waiting on its
    /// Cloud Machine to connect (used to suppress ghost blank-tab auto-creation).
    pub fn has_pending_card(&self) -> bool {
        self.pending_cloud_card.is_some()
    }

    /// Opens a fresh empty hosted Team Channel tab on `project_id` (or the
    /// active Cloud Machine) directly inside the unified global workbench.
    pub fn new_hosted_team_chat(
        &mut self,
        project_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if project_id.is_some_and(|id| !self.cloud_visible(id)) {
            return;
        }
        self.launcher
            .update(cx, |l, cx| l.new_hosted_team_chat(project_id, window, cx));
    }

    /// Activates a Cloud Machine from the ADE sidebar (either focusing/retargeting
    /// a blank chat composer in place or starting a fresh hosted task).
    #[allow(dead_code)]
    pub fn activate_cloud_machine(
        &mut self,
        project_id: String,
        new_team_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cloud_visible(&project_id) {
            return;
        }
        if new_team_chat
            && self
                .launcher
                .update(cx, |l, cx| l.ensure_cloud_chat_plane(&project_id, cx))
        {
            self.pending_cloud_card = None;
            self.workbench
                .update(cx, |w, cx| w.set_pending_card(None, cx));
            self.new_hosted_team_chat(Some(&project_id), window, cx);
            self.activate(
                Some(WorkspaceTarget::Cloud(project_id)),
                self.mounted_card.clone(),
                true,
                cx,
            );
            return;
        }
        self.new_session_on(Machine::cloud(project_id), None, window, cx);
    }

    /// Dual-Plane entry when switching to a Cloud Machine from Homepage, Header
    /// place menu, or Cloud popovers in ADE View:
    /// opens that Cloud Machine's most recently active listed card over the
    /// Control Plane at `0ms` (zero sandbox wake while right drawer is closed),
    /// or starts a fresh blank Cloud composer if no saved card exists yet.
    pub fn open_cloud_machine_from_entry(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_machine(Machine::cloud(project_id.to_owned()), window, cx);
    }

    #[cfg(any(test, feature = "dev-capture"))]
    pub(in crate::app) fn ensure_cloud_session_card(
        &mut self,
        project_id: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> String {
        let (card_id, _, changed) = self
            .library
            .ensure_cloud_session_card(project_id, session_id);
        if changed {
            self.persist();
            cx.notify();
        }
        card_id
    }

    /// Opens (or inserts as a sleeping Card and immediately activates) a
    /// specific hosted Cloud Agent `session_id` under `project_id` in ADE View
    /// (used by `"Open in PuppyOne"` deep links from Slack / IM).
    pub fn open_cloud_session(
        &mut self,
        project_id: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cloud_visible(project_id) {
            return;
        }
        let (card_id, local_session_id, changed) = self
            .library
            .ensure_cloud_session_card(project_id, session_id);
        if changed {
            self.persist();
        }
        self.show_card(&card_id, Some(local_session_id), window, cx);
    }

    /// Activates `machine` (Local or Cloud) by opening its most recently visited
    /// listed card at `0ms` (falling back to the top listed card in library
    /// order), or starting a fresh blank composer on `machine` when it has no
    /// saved cards yet. Emits [`SessionsEvent::Activated`] so `ActiveContext`,
    /// `RightSidebar`, and the top-right computer badge switch atomically.
    pub fn open_machine(&mut self, machine: Machine, window: &mut Window, cx: &mut Context<Self>) {
        if !self.machine_visible(&machine) {
            return;
        }
        let selected = match &machine {
            Machine::Remote(id) => {
                let Some(folder) = self.remote_chat_folder(id, cx) else {
                    return;
                };
                Some(folder)
            }
            _ => None,
        };
        let eligible = |card: &Card| {
            card.machine == machine
                && selected.as_ref().is_none_or(|folder| {
                    card.sessions
                        .iter()
                        .all(|s| s.remote_folder.as_deref() == Some(folder.as_str()))
                })
        };
        let latest_card = self
            .recent
            .iter()
            .rev()
            .find_map(|session_id| {
                let card = self.library.card_of(session_id)?;
                (eligible(card) && (self.listed(card) || self.live.contains_key(session_id)))
                    .then(|| card.id.clone())
            })
            .or_else(|| {
                self.library
                    .cards
                    .iter()
                    .find(|card| eligible(card) && self.listed(card))
                    .map(|card| card.id.clone())
            });
        if let Some(card_id) = latest_card {
            self.show_card(&card_id, None, window, cx);
        } else {
            self.new_session_on(machine, None, window, cx);
        }
    }

    /// Card `card`'s session focused there last, if it is still the card's.
    pub fn focused<'a>(&self, card: &'a Card) -> Option<&'a Session> {
        let id = self.focus.get(&card.id)?;
        card.sessions.iter().find(|c| c.id == *id)
    }

    /// How session `id` stands: `None` while it sleeps.
    pub fn state(&self, id: &str) -> Option<State> {
        self.live.get(id).map(|l| l.state)
    }

    /// Whether session `session` shows: saved, or its tab has left the
    /// composer (its first message went out, or its Agent started in a
    /// terminal).
    fn started(&self, session: &Session) -> bool {
        !session.is_draft()
            || self
                .live
                .get(&session.id)
                .is_some_and(|l| !l.state.is_draft())
    }

    fn has_started(&self, session: &str) -> bool {
        self.library
            .session(session)
            .is_some_and(|c| self.started(c))
    }

    /// Wait for history to load. Blank drafts do not count as started chats.
    pub(in crate::app) fn first_local_chat(&self) -> bool {
        self.loaded
            && self.active_machine().is_local()
            && !self.library.cards.iter().any(|card| {
                card.machine.is_local() && card.sessions.iter().any(|session| self.started(session))
            })
    }

    /// Whether card `card` is listed: one of its sessions has started.
    pub fn listed(&self, card: &Card) -> bool {
        self.machine_visible(&card.machine)
            && !self.directory_denied(card)
            && card.sessions.iter().any(|c| self.started(c))
    }

    /// `place`'s listed cards, in order.
    pub fn listed_rows(&self, place: &Place) -> Vec<Card> {
        self.library
            .rows(place)
            .filter(|c| self.listed(c))
            .cloned()
            .collect()
    }

    /// A live draft belongs to its computer and Space.
    fn unsent(
        &self,
        machine: &Machine,
        space: &Option<String>,
        remote_folder: Option<&str>,
    ) -> Option<String> {
        self.library
            .cards
            .iter()
            .find(|c| {
                &c.machine == machine
                    && &c.space == space
                    && !self.listed(c)
                    && c.sessions.iter().any(|x| {
                        self.live.contains_key(&x.id) && x.remote_folder.as_deref() == remote_folder
                    })
            })
            .map(|c| c.id.clone())
    }

    /// A session's mark: its Agent's, the shell's for a plain terminal, or
    /// (a new conversation) the Agent its prompt starts on.
    pub fn icon_key(&self, session: &Session, cx: &App) -> Option<String> {
        let seen = self.live.get(&session.id).and_then(|l| l.seen.as_ref());
        if let Some(key) = seen.and_then(|t| t.icon_key.clone()) {
            return Some(key);
        }
        // The directory can know the provider before the newly opened tab.
        let saved = seen
            .and_then(|t| t.retained.as_ref())
            .filter(|item| !session.awaiting_remote_identity(item))
            .or(session.saved.as_ref());
        match saved {
            Some(item @ RetainedItem::Chat { .. }) => item.provider_icon_key(),
            Some(item @ RetainedItem::Terminal { .. }) => Some(
                item.provider_icon_key()
                    .unwrap_or_else(|| SHELL_MARK.to_owned()),
            ),
            Some(RetainedItem::Panel { .. }) => None,
            _ => self
                .launcher
                .read(cx)
                .draft_icon_key(self.live.get(&session.id).map(|l| l.tab)),
        }
    }

    fn remote_hint(
        &self,
        key: &RemoteSessionKey,
    ) -> Option<po_client::application::computers::session_status::RemoteSessionState> {
        self.remote_states
            .get(key)?
            .after(self.retired_remote.get(key).copied())
    }

    /// What session `session`'s row shows.
    pub fn mark(&self, session: &str) -> Option<Mark> {
        #[cfg(any(test, feature = "dev-capture"))]
        if let Some(mark) = self.lab.get(session) {
            return Some(*mark);
        }
        let local_mark = Mark::of(self.state(session), self.unread.contains(session));
        if local_mark.is_some() {
            return local_mark;
        }
        let key = remote_key(self.library.session(session)?)?;
        Mark::from_remote(self.remote_hint(&key), self.remote_unread.contains(&key))
    }

    /// A card's most pressing mark.
    pub fn card_mark(&self, card: &Card) -> Option<Mark> {
        card.sessions.iter().filter_map(|c| self.mark(&c.id)).max()
    }

    /// Whether one of card `card`'s sessions is doing something closing
    /// it would cut off.
    pub fn card_busy(&self, card: &Card) -> bool {
        #[cfg(any(test, feature = "dev-capture"))]
        if card
            .sessions
            .iter()
            .any(|c| self.lab.get(&c.id).is_some_and(|m| *m >= Mark::Running))
        {
            return true;
        }
        card.sessions
            .iter()
            .any(|c| self.state(&c.id).is_some_and(State::busy))
    }

    // ------------------------------------------------------ what the tabs say

    /// The workbench changed: each session follows its tab (folder, title,
    /// what it reopens as, how it stands), a tab nobody opened here joins
    /// the card shown beside its open sessions (else it is a card of its
    /// own), and the card shown is the one whose pane has focus.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let workbench = self.workbench.read(cx);
        if !workbench.is_global_tabs() {
            return;
        }
        let mut tabs = workbench.global_tabs(cx);
        let home = crate::platform::paths::home_dir();
        let mut changed = false;
        let mut adopted = false;

        let known: HashSet<Id> = self.live.values().map(|l| l.tab).collect();
        for tab in tabs.iter_mut().filter(|t| !known.contains(&t.tab)) {
            let machine = Machine::from_tab_root(&tab.root);
            let mut session = match &machine {
                Machine::Cloud(project_id) => Session::cloud_draft(project_id.clone()),
                Machine::Remote(device_id) => {
                    let folder_id = Machine::remote_target_from_tab_root(&tab.root)
                        .map(|(_, f)| f.to_owned())
                        .unwrap_or_default();
                    Session::remote_draft(device_id.clone(), folder_id)
                }
                Machine::Local => Session::draft(None),
            };
            let duplicate_thread = match tab.retained.as_ref() {
                Some(RetainedItem::Chat {
                    thread: Some(thread),
                    ..
                }) => self
                    .library
                    .thread_owned_by_other(&session.id, &machine, thread),
                _ => false,
            };
            follow_tab(&mut session, tab, &home, !duplicate_thread);
            let id = session.id.clone();
            let beside = self.mounted_card.clone().filter(|card| {
                self.library.card(card).is_some_and(|c| {
                    c.machine == machine && c.sessions.iter().any(|x| self.live.contains_key(&x.id))
                })
            });
            let joined = tab.group.is_some()
                && beside
                    .is_some_and(|card| self.library.add_session(&card, session.clone(), None));
            if !joined {
                let card = Card::of(machine, None, session);
                if tab.group.is_some() {
                    self.mounted_card = Some(card.id.clone());
                }
                self.library.insert_first(card);
            }
            self.live.insert(id, Live::new(tab.tab, State::of(tab)));
            adopted |= tab.group.is_some();
            changed = true;
        }

        let listed_before: HashSet<String> = self
            .library
            .cards
            .iter()
            .filter(|c| self.listed(c))
            .map(|c| c.id.clone())
            .collect();
        let mut by_tab: HashMap<_, _> = tabs.into_iter().map(|t| (t.tab, t)).collect();
        let mut focused = None;
        let ids: Vec<String> = self.live.keys().cloned().collect();
        for id in ids {
            let Some(mut tab) = self.live.get(&id).and_then(|l| by_tab.remove(&l.tab)) else {
                continue;
            };
            let duplicate_thread = match tab.retained.as_ref() {
                Some(RetainedItem::Chat {
                    thread: Some(thread),
                    ..
                }) => {
                    let machine = Machine::from_tab_root(&tab.root);
                    self.library.thread_owned_by_other(&id, &machine, thread)
                }
                _ => false,
            };
            if let Some(session) = self.library.session_mut(&id) {
                changed |= follow_tab(session, &mut tab, &home, !duplicate_thread);
            }
            if tab.active {
                focused = Some(id.clone());
            }
            let state = State::of(&tab);
            let seen = !self.chat_hidden
                && self
                    .shown()
                    .is_some_and(|c| self.library.card_of(&id).is_some_and(|card| card.id == c));
            let live = self.live.get_mut(&id).expect("listed above");
            let activity_changed = live.state.busy() != state.busy();
            if live.state.busy() && !state.busy() {
                if !seen {
                    self.unread.insert(id.clone());
                }
                if matches!(state, State::Agent(AgentState::Idle | AgentState::Failed))
                    && let Some(key) = self.library.session(&id).and_then(remote_key)
                    && let Some(hint) = self.remote_states.get(&key)
                {
                    self.retired_remote.insert(key, hint.version);
                }
            }
            live.state = state;
            live.seen = Some(tab);
            if activity_changed
                && !state.is_draft()
                && let Some(session) = self.library.session_mut(&id)
            {
                session.updated_at_ms = Some(crate::clock::now_ms());
                changed = true;
            }
        }
        // Keep unsent blank draft cards homed on whatever Machine the user
        // targeted in place via the Place picker (This Mac <-> Cloud A <-> Cloud B).
        let draft_rehomes: Vec<(String, Machine)> = self
            .library
            .cards
            .iter()
            .filter(|c| c.is_draft() && c.sessions.len() == 1)
            .filter_map(|c| {
                let target = c.sessions[0].machine();
                (target != c.machine).then(|| (c.id.clone(), target))
            })
            .collect();
        for (card, target_machine) in draft_rehomes {
            changed |= self.library.rehome_card(&card, target_machine, None);
        }
        // A card whose first session just started joins the list at the top
        // of its session's target Machine (handles blank drafts whose Machine
        // was switched in place via the Place picker before sending).
        let started: Vec<(String, Machine, Place)> = self
            .library
            .cards
            .iter()
            .filter(|c| !listed_before.contains(&c.id) && self.listed(c))
            .map(|c| {
                let target_machine = c
                    .sessions
                    .first()
                    .map(Session::machine)
                    .unwrap_or_else(|| c.machine.clone());
                (c.id.clone(), target_machine, c.place())
            })
            .collect();
        for (card, target_machine, place) in started {
            if let Some(c) = self.library.card_mut(&card) {
                let now = crate::clock::now_ms();
                for session in &mut c.sessions {
                    if session.updated_at_ms.is_none() {
                        session.updated_at_ms = Some(now);
                        changed = true;
                    }
                }
            }
            if place.machine != target_machine {
                changed |= self.library.rehome_card(&card, target_machine, None);
            } else {
                changed |= self.library.move_to(&card, place, None);
            }
        }
        if self.pending_cloud_card.is_none()
            && let Some(session) = focused
            && let Some(card) = self.library.card_of(&session).map(|c| c.id.clone())
        {
            self.focus.insert(card.clone(), session);
            self.mounted_card = Some(card);
        }
        if adopted {
            self.arrange(cx);
        }
        if changed {
            self.persist();
        }
        cx.notify();
    }

    /// Tab `tab` is gone. A terminal is a process, so it goes with its tab;
    /// so does a conversation never sent. A conversation that ran sleeps and reopens when
    /// its card is shown. The panes left in the card shown share its width
    /// again.
    fn tab_closed(&mut self, tab: Id, cx: &mut Context<Self>) {
        let Some(id) = self.session_of_tab(tab) else {
            return;
        };
        let live = self.live.remove(&id).expect("bound to the tab");
        // A removed session left the library before its tab closed.
        let Some(card) = self.library.card_of(&id).map(|c| c.id.clone()) else {
            return cx.notify();
        };
        let goes = matches!(live.state, State::Panel)
            || live.state.is_terminal()
            || self.library.session(&id).is_some_and(Session::is_draft);
        if goes {
            self.library.remove_session(&id);
            self.unread.remove(&id);
            self.recent.retain(|r| *r != id);
            if self.focus.get(&card) == Some(&id) {
                self.focus.remove(&card);
            }
            self.persist();
        }
        if self.mounted_card.as_deref() == Some(card.as_str()) {
            if self.library.card(&card).is_some() {
                self.arrange(cx);
            } else {
                self.mounted_card = None;
            }
        }
        cx.notify();
    }

    /// What the panes ask: a pane moved, a card dropped among them, a new
    /// conversation beside one, a pane closed; and the tabs that went.
    fn workbench_event(
        &mut self,
        event: &AgentBenchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AgentBenchEvent::ChatSubmitted(tab) => {
                if let Some(id) = self.session_of_tab(*tab)
                    && self.library.record_send(&id)
                {
                    self.persist();
                    cx.emit(SessionsEvent::LocalSubmitted { session: id });
                    cx.notify();
                }
            }
            AgentBenchEvent::GlobalTabClosed(tab) => self.tab_closed(*tab, cx),
            AgentBenchEvent::PaneDropped { tab, target, edge } => {
                let (Some(session), Some(target)) =
                    (self.session_of_tab(*tab), self.session_of_tab(*target))
                else {
                    return;
                };
                let Some(card) = self.library.card_of(&target).map(|c| c.id.clone()) else {
                    return;
                };
                if self
                    .library
                    .move_session(&session, &card, Some((&target, *edge)))
                {
                    self.show_card(&card, Some(session), window, cx);
                }
            }
            AgentBenchEvent::CardDropped {
                card: source,
                target,
                edge,
            } => {
                let Some(target) = self.session_of_tab(*target) else {
                    return;
                };
                let Some(card) = self.library.card_of(&target).map(|c| c.id.clone()) else {
                    return;
                };
                let first = self
                    .library
                    .card(source)
                    .and_then(|c| c.sessions.first())
                    .map(|c| c.id.clone());
                if self.library.merge(source, &card, Some((&target, *edge))) {
                    self.show_card(&card, first, window, cx);
                }
            }
            AgentBenchEvent::GlobalPanesResized => self.keep_sizes(cx),
            AgentBenchEvent::NewTerminalBeside(tab) => self.terminal_beside(*tab, window, cx),
            AgentBenchEvent::Split { tab, edge } => self.new_beside(*tab, *edge, window, cx),
            AgentBenchEvent::Close(tab) => self.close_pane(*tab, window, cx),
            AgentBenchEvent::PrivateCloudChat { source } => {
                let Some(source) = source.upgrade() else {
                    return;
                };
                let Some(link) = source.read(cx).slack_link(cx) else {
                    return;
                };
                let project = &link.project_id;
                let controller = source.read(cx).controller();
                let draft = controller.snapshot();
                let Some(images) = controller.private_chat_images() else {
                    return;
                };
                if draft.references.len() != images.len()
                    || (draft.draft.trim().is_empty() && images.is_empty())
                {
                    return;
                }
                let attachments = images
                    .into_iter()
                    .map(
                        |image| po_client::cloud_access::chat_metadata::CloudAttachment {
                            kind: "image".into(),
                            name: image.name,
                            mime_type: image.mime_type,
                            data_base64: image.data_base64,
                        },
                    )
                    .collect();
                // No restore ID, no sharing and no reuse of another launcher's draft.
                let (group, tab) = if self.workbench.read(cx).is_global_tabs() {
                    let machine = Machine::cloud(project.to_owned());
                    let previous = self.mounted_card.clone();
                    self.open_session_on(machine.clone(), None, false, window, cx);
                    let Some(card_id) = self
                        .mounted_card
                        .as_ref()
                        .filter(|c| Some(*c) != previous.as_ref())
                    else {
                        return;
                    };
                    let Some(card) = self
                        .library
                        .card(card_id)
                        .filter(|c| c.machine == machine && c.is_draft())
                    else {
                        return;
                    };
                    let Some(tab) = card
                        .sessions
                        .first()
                        .and_then(|s| self.live.get(&s.id))
                        .map(|l| l.tab)
                    else {
                        return;
                    };
                    let Some(group) = self.workbench.read(cx).group_of(tab) else {
                        return;
                    };
                    (group, Some(tab))
                } else {
                    let Some(group) = self.workbench.read(cx).active_group_id() else {
                        return;
                    };
                    (group, None)
                };
                let launched = self.launcher.update(cx, |l, cx| {
                    l.launch_hosted_with_prompt(
                        project,
                        group,
                        tab,
                        draft.draft.clone(),
                        attachments,
                        false,
                        window,
                        cx,
                    )
                });
                if launched {
                    let controller = source.read(cx).controller();
                    controller.set_draft(String::new());
                    for reference in &draft.references {
                        controller.remove_reference(&reference.id);
                    }
                }
            }
            AgentBenchEvent::ForkCloudTask {
                root,
                title,
                owner_name,
            } => {
                if !self.workbench.read(cx).is_global_tabs() {
                    return;
                }
                let Some(project_id) = Machine::cloud_project_from_tab_root(root)
                    .map(str::to_owned)
                    .or_else(|| self.hosted_project(cx))
                else {
                    return;
                };
                let seed = match owner_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                {
                    Some(name) => crate::localization::tf(
                        "cloud.agent.task.forkSeed",
                        &[
                            ("name", crate::localization::Arg::Text(name.to_owned())),
                            ("title", crate::localization::Arg::Text(title.clone())),
                        ],
                    ),
                    None => crate::localization::tf(
                        "cloud.agent.task.forkSeedAnon",
                        &[("title", crate::localization::Arg::Text(title.clone()))],
                    ),
                };
                self.new_session_on(Machine::cloud(project_id), None, window, cx);
                if let Some(card_id) = self.mounted_card.clone()
                    && let Some(session_id) = self
                        .library
                        .card(&card_id)
                        .and_then(|c| c.sessions.first())
                        .map(|s| s.id.clone())
                    && let Some(tab) = self.live.get(&session_id).map(|l| l.tab)
                {
                    let group = self.workbench.read(cx).group_of(tab).unwrap_or(0);
                    let slot = super::agent_bench::LauncherSlot::of(group, Some(tab));
                    self.launcher.update(cx, |l, cx| {
                        l.seed_draft_prompt(slot, group, Some(tab), seed, window, cx);
                    });
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn visible_session_for_tab(&self, tab: Id) -> Option<&Session> {
        let card = self.library.card(self.shown()?)?;
        card.sessions.iter().find(|session| {
            self.live
                .get(&session.id)
                .is_some_and(|live| live.tab == tab)
        })
    }

    pub(in crate::app) fn chat_title_for_tab(&self, tab: Id) -> Option<&str> {
        self.visible_session_for_tab(tab)?.chat_title()
    }

    fn session_of_tab(&self, tab: Id) -> Option<String> {
        self.live
            .iter()
            .find(|(_, l)| l.tab == tab)
            .map(|(id, _)| id.clone())
    }

    /// The card shown sits on the right as its layout splits it, the
    /// focused session active.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self
            .mounted_card
            .as_ref()
            .and_then(|c| self.library.card(c))
        else {
            return;
        };
        let tree = card
            .layout()
            .to_tree(&|session: &str| self.live.get(session).map(|l| l.tab));
        let active = self
            .focus
            .get(&card.id)
            .and_then(|c| self.live.get(c))
            .map(|l| l.tab);
        self.workbench
            .update(cx, |w, cx| w.show_panes(tree.as_ref(), active, cx));
    }

    /// The user let go of a divider: the card shown keeps its new sizes.
    fn keep_sizes(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.workbench.read(cx).shown_panes() else {
            return;
        };
        let Some(card) = self.mounted_card.clone() else {
            return;
        };
        let live = &self.live;
        let tab = |session: &str| live.get(session).map(|l| l.tab);
        let changed = self
            .library
            .card_mut(&card)
            .and_then(|c| c.layout_mut())
            .is_some_and(|layout| layout.take_shares(&tree, &tab));
        if changed {
            self.persist();
        }
    }

    /// The new conversations of card `card` nobody typed in close, and go with
    /// their tabs.
    fn close_untouched(&mut self, card: &str, cx: &mut Context<Self>) {
        let Some(card) = self.library.card(card) else {
            return;
        };
        let untouched: Vec<Id> = card
            .sessions
            .iter()
            .filter(|c| c.is_draft())
            .filter_map(|c| {
                let live = self.live.get(&c.id)?;
                let group = live.seen.as_ref().filter(|t| t.launcher)?.group?;
                self.launcher
                    .read(cx)
                    .is_untouched_blank_launcher(group, live.tab, cx)
                    .then_some(live.tab)
            })
            .collect();
        for tab in untouched {
            self.workbench
                .update(cx, |w, cx| w.close_tab_silently(tab, cx));
        }
    }

    /// Before another conversation opens in `root`: when `root` holds all the conversations
    /// it may, the unseen one shown longest ago that is doing nothing
    /// sleeps. Only conversations sleep (and reopen); a terminal is a
    /// process.
    fn make_room(&mut self, root: &Path, cx: &mut Context<Self>) {
        if self.workbench.read(cx).can_create_for(root, ItemKind::Chat) {
            return;
        }
        let rank = |id: &str| self.recent.iter().position(|r| r == id);
        let sleeper = self
            .live
            .iter()
            .filter(|(_, l)| {
                l.state.may_sleep()
                    && l.seen
                        .as_ref()
                        .is_some_and(|t| t.root.as_path() == root && t.group.is_none())
            })
            .filter(|(id, _)| {
                self.library
                    .session(id)
                    .is_some_and(|c| matches!(c.saved, Some(RetainedItem::Chat { .. })))
            })
            .min_by_key(|(id, _)| rank(id))
            .map(|(_, l)| l.tab);
        if let Some(tab) = sleeper {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
        }
    }

    /// A Home bookmark is only a hint. Never synthesize a missing card or draft.
    pub(in crate::app) fn restore_card(
        &mut self,
        machine: &Machine,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(card) = self.library.card(id) else {
            return false;
        };
        if card.machine != *machine
            || (!self.listed(card) && !card.sessions.iter().any(|s| self.live.contains_key(&s.id)))
        {
            return false;
        }
        if self.shown() != Some(id) {
            self.show_card(id, None, window, cx);
        }
        self.shown() == Some(id) && self.chat_visible(cx)
    }

    pub(in crate::app) fn set_chat_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.chat_hidden == hidden {
            return;
        }
        self.chat_hidden = hidden;
        if !hidden && let Some(card) = self.shown().and_then(|id| self.library.card(id)) {
            for session in &card.sessions {
                self.unread.remove(&session.id);
            }
        }
        self.sync_active_reader(cx);
        cx.notify();
    }

    fn sync_active_reader(&self, cx: &mut App) {
        let active = self
            .shown()
            .filter(|_| !self.chat_hidden)
            .and_then(|id| self.library.card(id))
            .and_then(|card| self.focused(card).or(card.sessions.first()))
            .and_then(|s| Some((s.remote_device.clone()?, s.thread_id()?.to_owned())));
        crate::features::computers::server_status_feed(cx).update(cx, |feed, cx| {
            if let Some((dev, thread)) = &active {
                feed.mark_seen(dev, thread, cx);
            }
            feed.set_active_session(active, cx);
        });
    }

    // ------------------------------------------------------------ commands

    /// A blank launcher opened by switching computers is not a chat yet.
    pub(in crate::app) fn has_composer_content(&self, cx: &App) -> bool {
        self.shown()
            .and_then(|id| self.library.card(id))
            .is_some_and(|card| card.sessions.iter().any(|session| {
                let Some(live) = self.live.get(&session.id) else { return false };
                let Some(group) = live.seen.as_ref().filter(|t| t.launcher).and_then(|t| t.group)
                    else { return false };
                !self.launcher.read(cx).is_untouched_blank_launcher(group, live.tab, cx)
            }))
    }

    /// Clicking a visible, live card only returns keyboard focus. In particular
    /// do not publish a fresh navigation or retry a partially restored pane.
    pub(in crate::app) fn refocus_shown(&self, id: &str, window: &mut Window, cx: &mut App) -> bool {
        if self.chat_hidden || self.has_pending_card() || self.shown() != Some(id)
            || self.context().card() != Some(id)
            || !self.library.card(id).is_some_and(|card| {
                self.listed(card) && card.sessions.iter().all(|s| self.live.contains_key(&s.id))
            })
        {
            return false;
        }
        self.workbench.update(cx, |bench, cx| bench.focus_active(window, cx));
        true
    }

    /// Shows card `id` on the right, its sleeping sessions reopened (a
    /// terminal as a new shell in its folder), `focus` (else the session
    /// focused there last) active. The card left behind loses the new conversations
    /// nobody typed in.
    pub fn show_card(
        &mut self,
        id: &str,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .library
            .card(id)
            .is_some_and(|c| !self.machine_visible(&c.machine))
        {
            return;
        }
        if let Some(card) = self.library.card(id)
            && let Machine::Remote(device) = &card.machine
            && card.sessions.iter().any(|s| {
                s.remote_folder.as_deref().is_none_or(|folder| {
                    crate::features::computers::current(cx)
                        .and_then(|h| h.remote_agent_for(device, Some(folder)))
                        .is_none()
                })
            })
        {
            return;
        }
        // Never reopen an incomplete remote record as a local conversation.
        if let Some(card) = self.library.card(id)
            && card.sessions.iter().any(|session| {
                match (
                    &card.machine,
                    &session.remote_device,
                    &session.remote_folder,
                ) {
                    (Machine::Remote(device), Some(id), Some(folder)) => {
                        id.is_empty()
                            || folder.is_empty()
                            || !device.eq_ignore_ascii_case(id)
                            || session.cloud_project.is_some()
                    }
                    (Machine::Remote(_), _, _) => true,
                    (_, None, None) => false,
                    _ => true,
                }
            })
        {
            return;
        }
        if let Some(left) = self.mounted_card.clone().filter(|c| c != id)
            && self
                .library
                .card(&left)
                .zip(self.library.card(id))
                .is_some_and(|(a, b)| a.machine == b.machine)
        {
            self.close_untouched(&left, cx);
        }
        let Some(card) = self.library.card(id).cloned() else {
            return;
        };
        self.pending_cloud_card = None;
        let home = crate::platform::paths::home_dir();
        for session in &card.sessions {
            if self.live.contains_key(&session.id) {
                continue;
            }
            let Some(item) = session.saved.clone() else {
                // A new conversation whose tab is gone has nothing to show.
                self.library.remove_session(&session.id);
                continue;
            };
            // A panel is local UI even on a cloud card. Reopening it requires no connection.
            if matches!(&item, RetainedItem::Panel { .. }) {
                let root = match (
                    &session.cloud_project,
                    &session.remote_device,
                    &session.remote_folder,
                ) {
                    (Some(project), _, _) => Machine::cloud_tab_root(project),
                    (_, Some(device), Some(folder)) => Machine::remote_tab_root(device, folder),
                    _ => session.folder.clone().unwrap_or_else(|| home.clone()),
                };
                if let Some((_, tab)) = self
                    .workbench
                    .update(cx, |w, cx| w.open_retained(root, item, window, cx))
                {
                    self.live
                        .insert(session.id.clone(), Live::new(tab, State::Panel));
                }
                continue;
            }
            if let Some(project_id) = &session.cloud_project {
                let chat_plane_ready = self
                    .launcher
                    .update(cx, |l, cx| l.ensure_cloud_chat_plane(project_id, cx));
                if !chat_plane_ready {
                    // Fallback only when no authenticated Control Plane is
                    // available yet: keep left-sidebar selection locked and
                    // render the centered pending card rather than a blank draft.
                    self.pending_cloud_card = Some(PendingCloudCard {
                        project_id: project_id.clone(),
                        card_id: card.id.clone(),
                        focus: focus.clone(),
                        generation: self.context().generation(),
                    });
                    continue;
                }
                let root = Machine::cloud_tab_root(project_id);
                self.make_room(&root, cx);
                let state = State::reopening(&item);
                if let Some((_, tab)) = self
                    .workbench
                    .update(cx, |w, cx| w.open_retained(root, item, window, cx))
                {
                    self.live.insert(session.id.clone(), Live::new(tab, state));
                }
            } else if let (Some(device_id), Some(folder_id)) =
                (&session.remote_device, &session.remote_folder)
            {
                let root = Machine::remote_tab_root(device_id, folder_id);
                self.make_room(&root, cx);
                let state = State::reopening(&item);
                if let Some((_, tab)) = self
                    .workbench
                    .update(cx, |w, cx| w.open_retained(root, item, window, cx))
                {
                    self.live.insert(session.id.clone(), Live::new(tab, state));
                }
            } else {
                let root = session.folder.clone().unwrap_or_else(|| home.clone());
                self.make_room(&root, cx);
                self.launcher
                    .update(cx, |l, cx| l.allow_root(root.clone(), cx));
                let state = State::reopening(&item);
                if let Some((_, tab)) = self
                    .workbench
                    .update(cx, |w, cx| w.open_retained(root, item, window, cx))
                {
                    self.live.insert(session.id.clone(), Live::new(tab, state));
                }
            }
        }
        let Some(card) = self.library.card(id).cloned() else {
            self.workbench
                .update(cx, |w, cx| w.set_pending_card(None, cx));
            self.persist();
            return cx.notify();
        };
        if let Some(session) = focus {
            self.focus.insert(card.id.clone(), session);
        }
        self.mounted_card = Some(card.id.clone());
        for session in &card.sessions {
            self.unread.remove(&session.id);
            self.recent.retain(|r| *r != session.id);
            self.recent.push(session.id.clone());
        }
        let pending_view = self.pending_cloud_card.as_ref().map(|pending| PendingCard {
            root: Machine::cloud_tab_root(&pending.project_id),
            title: card
                .title()
                .map(str::to_owned)
                .unwrap_or_else(|| crate::localization::t("puppytwo.sidebar.newChat").to_owned()),
        });
        self.workbench
            .update(cx, |w, cx| w.set_pending_card(pending_view, cx));
        self.arrange(cx);
        if self.pending_cloud_card.is_none() {
            self.workbench
                .update(cx, |w, cx| w.focus_active(window, cx));
        }
        let focused_session = self.focused(&card).or(card.sessions.first());
        let target = match &card.machine {
            Machine::Remote(device_id) => {
                let Some(folder_id) = focused_session.and_then(|s| s.remote_folder.clone()) else {
                    return;
                };
                Some(WorkspaceTarget::Remote {
                    device_id: device_id.clone(),
                    folder_id,
                })
            }
            Machine::Cloud(project_id) => Some(WorkspaceTarget::Cloud(project_id.clone())),
            Machine::Local => focused_session
                .and_then(|s| s.folder.clone())
                .map(WorkspaceTarget::Local),
        };
        self.activate(target, Some(card.id.clone()), card.is_draft(), cx);
        self.sync_active_reader(cx);
        self.persist();
        cx.notify();
    }

    /// Prepare a local, unsent prompt. Never replace a typed draft, attachments,
    /// a history view, or a prompt that is already being submitted.
    pub(in crate::app) fn design_style(
        &mut self,
        root: PathBuf,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !root.symlink_metadata().is_ok_and(|m| m.is_dir())
            || !root
                .parent()
                .is_some_and(|d| d.symlink_metadata().is_ok_and(|m| m.is_dir()))
        {
            return false;
        }
        let blank = |this: &Self, cx: &App| {
            let card = this.unsent(&Machine::Local, &None, None)?;
            let session = this.library.card(&card)?.sessions.first()?;
            let tab = this.live.get(&session.id)?.tab;
            let group = this.workbench.read(cx).group_of(tab)?;
            this.launcher
                .read(cx)
                .can_seed_prompt(group, tab, cx)
                .then_some((group, tab))
        };
        if self.unsent(&Machine::Local, &None, None).is_some() && blank(self, cx).is_none() {
            return false;
        }
        self.new_session(None, window, cx);
        let Some((group, tab)) = blank(self, cx) else {
            return false;
        };
        let slot = super::agent_bench::LauncherSlot::of(group, Some(tab));
        self.launcher.update(cx, |l, cx| {
            l.set_draft_folder(slot, group, tab, root.clone(), window, cx);
        });
        if self.workbench.read(cx).tab_root(tab) != Some(&root) {
            return false;
        }
        self.launcher.update(cx, |l, cx| {
            l.seed_draft_prompt(slot, group, Some(tab), prompt, window, cx);
        });
        true
    }

    /// Once a folder has been selected, a missing Agent grant must disable
    /// the action rather than starting a chat in a different folder.
    pub fn remote_chat_folder(&self, device_id: &str, cx: &App) -> Option<String> {
        if self.active_machine() == Machine::remote(device_id)
            && self.context().workspace().is_none()
        {
            return None;
        }
        let selected = self.selected_remote_folder(device_id);
        let catalog = crate::features::computers::current(cx)?;
        let host = catalog.other_device(device_id)?;
        if !catalog.reachable(host, cx) {
            return None;
        }
        let folder = host.entry_project(selected.as_deref())?;
        folder.agent().then(|| folder.id.clone())
    }

    /// One binding for both a new card and a split pane. A remote draft
    /// must have an exact folder before it can become a workbench tab.
    fn draft_on(machine: &Machine, folder: Option<&str>) -> Option<(Session, PathBuf)> {
        Some(match machine {
            Machine::Local => (Session::draft(None), crate::platform::paths::home_dir()),
            Machine::Cloud(id) => (Session::cloud_draft(id), Machine::cloud_tab_root(id)),
            Machine::Remote(id) => {
                let folder = folder?;
                (
                    Session::remote_draft(id, folder),
                    Machine::remote_tab_root(id, folder),
                )
            }
        })
    }

    /// The same ADE launcher as the computer pencil. The group supplies only
    /// the location; no card is listed and no prompt is submitted here.
    pub(in crate::app) fn local_launcher_at(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !root.is_absolute() || !Machine::from_tab_root(&root).is_local() {
            return;
        }
        self.new_session(None, window, cx);
        let Some((group, tab)) = self.workbench.read(cx).active_blank_launcher() else {
            return;
        };
        let Some(id) = self.session_of_tab(tab) else {
            return;
        };
        if !self
            .library
            .card_of(&id)
            .is_some_and(|c| c.machine.is_local() && c.space.is_none() && !self.listed(c))
        {
            return;
        }
        let slot = super::agent_bench::LauncherSlot::of(group, Some(tab));
        self.launcher.update(cx, |l, cx| {
            l.set_draft_folder(slot, group, tab, root, window, cx);
        });
    }

    /// A new conversation on `This Mac`, as a card of its own in `space`.
    pub fn new_session(
        &mut self,
        space: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_session_on(Machine::Local, space, window, cx);
    }

    /// A new conversation on the requested machine and path,
    /// reusing an untouched unsent blank launcher in place (zero tab/TextInput
    /// rebuild) when one already exists.
    pub fn new_session_on(
        &mut self,
        machine: Machine,
        space: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_session_on(machine, space, true, window, cx);
    }

    fn open_session_on(
        &mut self,
        machine: Machine,
        space: Option<String>,
        reuse_blank: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.machine_visible(&machine) {
            return;
        }
        self.pending_cloud_card = None;
        self.workbench
            .update(cx, |w, cx| w.set_pending_card(None, cx));
        let folder = machine
            .remote_id()
            .and_then(|id| self.remote_chat_folder(id, cx));
        let Some((session, root)) = Self::draft_on(&machine, folder.as_deref()) else {
            return;
        };
        if reuse_blank && let Some(card_id) = self.unsent(&machine, &space, folder.as_deref()) {
            return self.show_card(&card_id, None, window, cx);
        }
        self.make_room(&root, cx);
        let session_id = session.id.clone();
        let card = Card::of(machine.clone(), space, session);
        let card_id = card.id.clone();
        self.library.insert_first(card);
        match self
            .launcher
            .update(cx, |l, cx| l.open_blank_chat(root, window, cx))
        {
            Some((_, tab)) => {
                self.live.insert(
                    session_id.clone(),
                    Live::new(tab, State::Agent(AgentState::Draft)),
                );
                self.show_card(&card_id, Some(session_id), window, cx);
            }
            None => {
                self.library.remove(&card_id);
                cx.notify();
            }
        }
    }

    /// Resolve the actual tab at click time. Never take a directory, command,
    /// remote identity or process id from an installed template.
    fn terminal_beside(&mut self, tab: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.session_of_tab(tab) else {
            return;
        };
        let Some(card) = self.library.card_of(&source) else {
            return;
        };
        if self.shown() != Some(card.id.as_str())
            || card.sessions.len() >= CARD_SESSIONS
            || !card
                .sessions
                .iter()
                .any(|s| s.id == source && s.machine() == Machine::Local)
        {
            return;
        }
        let card = card.id.clone();
        let Some(root) = self.workbench.read(cx).tab_root(tab).cloned() else {
            return;
        };
        if !self
            .workbench
            .read(cx)
            .can_create_for(&root, ItemKind::Terminal)
        {
            return;
        }
        let item = RetainedItem::Terminal {
            title: crate::features::terminal::path_label(&root),
            runtime: None,
        };
        let mut session = Session::draft(Some(root.clone()));
        session.saved = Some(item.clone());
        let id = session.id.clone();
        if !self
            .library
            .add_session(&card, session, Some((&source, Edge::Right)))
        {
            return;
        }
        if let Some((_, new_tab)) = self
            .workbench
            .update(cx, |w, cx| w.open_retained(root, item, window, cx))
        {
            self.live.insert(
                id.clone(),
                Live::new(new_tab, State::Terminal(state::TerminalState::Starting)),
            );
            self.show_card(&card, Some(id), window, cx);
        } else {
            self.library.remove_session(&id);
        }
    }

    /// A new conversation on pane `tab`'s `edge`, in its card, inheriting the
    /// parent pane's machine and, on a remote computer, its exact grant.
    fn new_beside(&mut self, tab: Id, edge: Edge, window: &mut Window, cx: &mut Context<Self>) {
        let Some(after) = self.session_of_tab(tab) else {
            return;
        };
        let Some(card) = self.library.card_of(&after) else {
            return;
        };
        if card.sessions.len() >= CARD_SESSIONS {
            return;
        }
        let Some(parent) = card.sessions.iter().find(|x| x.id == after) else {
            return;
        };
        let Some((session, root)) =
            Self::draft_on(&parent.machine(), parent.remote_folder.as_deref())
        else {
            return;
        };
        let card = card.id.clone();
        self.make_room(&root, cx);
        let session_id = session.id.clone();
        if !self
            .library
            .add_session(&card, session, Some((&after, edge)))
        {
            return;
        }
        match self
            .launcher
            .update(cx, |l, cx| l.open_blank_chat(root, window, cx))
        {
            Some((_, tab)) => {
                self.live.insert(
                    session_id.clone(),
                    Live::new(tab, State::Agent(AgentState::Draft)),
                );
                self.show_card(&card, Some(session_id), window, cx);
            }
            None => {
                self.library.remove_session(&session_id);
                cx.notify();
            }
        }
    }

    /// Pane `tab` closes. A terminal ends (asked about first while a command
    /// runs) and a new conversation never sent goes, both with their tabs. A
    /// conversation stays listed: it leaves a card of several for a card of
    /// its own, or, alone, gives the window back to a new conversation.
    fn close_pane(&mut self, tab: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_of_tab(tab) else {
            return;
        };
        let Some((card, shared)) = self
            .library
            .card_of(&session)
            .map(|c| (c.id.clone(), c.sessions.len() > 1))
        else {
            return;
        };
        if self
            .live
            .get(&session)
            .is_some_and(|l| l.state.is_terminal())
        {
            self.close_terminal(&session, cx);
        } else if self
            .live
            .get(&session)
            .is_some_and(|l| l.state == State::Panel)
        {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            if !shared {
                self.new_session(None, window, cx);
            }
        } else if !self.has_started(&session) {
            // The new conversation the window rests on has nowhere to go.
            if shared {
                self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            }
        } else if !shared {
            self.new_session(None, window, cx);
        } else if self.library.take_out(&session, None).is_some() {
            self.show_card(&card, None, window, cx);
        }
    }

    /// Resolves the started session, owning card, and machine for a pane being
    /// dragged from [`AgentBench`] so the sidebar can validate drop zones live.
    pub fn pane_drag_source(&self, tab: Id) -> Option<PaneDragSource> {
        let session_id = self.session_of_tab(tab).filter(|c| self.has_started(c))?;
        let card = self.library.card_of(&session_id)?;
        Some(PaneDragSource {
            session_id,
            card_id: card.id.clone(),
            machine: card.machine.clone(),
            shared: card.sessions.len() >= 2,
        })
    }

    /// Handles a pane dragged by its header grip and dropped onto the sidebar:
    /// - [`PaneDrop::CombineInto`]: merges the session into an existing card on
    ///   the same machine (forming or expanding a multi-pane card).
    /// - [`PaneDrop::Standalone`]: pulls the session out of a multi-pane card
    ///   as its own standalone card at the requested gap/place, or repositions
    ///   an already standalone card there.
    pub fn drop_pane(
        &mut self,
        tab: Id,
        target: PaneDrop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(source) = self.pane_drag_source(tab) else {
            return false;
        };
        let (moved, combined_into) = match target {
            PaneDrop::CombineInto { card_id } => {
                if card_id == source.card_id {
                    return false;
                }
                let can_combine = self.library.card(&card_id).is_some_and(|c| {
                    !c.is_draft() && c.machine == source.machine && c.sessions.len() < CARD_SESSIONS
                });
                if !can_combine {
                    return false;
                }
                let ok = self
                    .library
                    .move_session(&source.session_id, &card_id, None);
                (ok, ok.then_some(card_id))
            }
            PaneDrop::Standalone { place, placement } => {
                let target_place = place.unwrap_or_else(|| Place::loose(source.machine.clone()));
                let dest =
                    self.library
                        .take_out_at(&source.session_id, Some(target_place), placement);
                (dest.is_some(), None)
            }
        };
        if !moved {
            return false;
        }
        // The card it left stays shown without it, unless it went.
        if let Some(card_id) = combined_into {
            if self.mounted_card.as_deref() == Some(source.card_id.as_str())
                && self.library.card(&source.card_id).is_some()
            {
                self.show_card(&source.card_id, None, window, cx);
            } else {
                self.show_card(&card_id, Some(source.session_id), window, cx);
            }
        } else if source.shared
            && self.mounted_card.as_deref() == Some(source.card_id.as_str())
            && self.library.card(&source.card_id).is_some()
        {
            self.show_card(&source.card_id, None, window, cx);
        } else {
            self.persist();
            cx.notify();
        }
        true
    }

    /// Terminal `session` closes: its process ends (asked about first while a
    /// command runs), and it leaves its card with its tab.
    pub fn close_terminal(&mut self, session: &str, cx: &mut Context<Self>) {
        match self.live.get(session).map(|l| l.tab) {
            Some(tab) => self.workbench.update(cx, |w, cx| w.close_tab(tab, cx)),
            None => {
                if self.library.remove_session(session).is_some() {
                    self.persist();
                }
            }
        }
        cx.notify();
    }

    /// Removes card `id` from the sidebar and closes any open tabs for it.
    /// Nothing is removed while it works.
    pub fn remove_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(card) = self.library.card(id) else {
            return;
        };
        if self.card_busy(card) {
            return;
        }
        let tabs: Vec<Id> = card
            .sessions
            .iter()
            .filter_map(|c| self.live.get(&c.id).map(|l| l.tab))
            .collect();
        if !self.library.remove_card(id) {
            return;
        }
        for tab in tabs {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
        }
        self.persist();
        cx.notify();
    }

    pub fn remove_session_group(&mut self, space: &str, cx: &mut Context<Self>) {
        if self
            .library
            .space(space)
            .is_some_and(|group| self.project_view(&group.machine).is_some())
        {
            // Removing a label must not dismiss chats, close panes or change an execution root.
            self.library.spaces.retain(|g| g.id != space);
            for card in &mut self.library.cards {
                if card.space.as_deref() == Some(space) {
                    card.space = None;
                }
            }
            self.persist();
            cx.notify();
            return;
        }
        let cards: Vec<Card> = self
            .library
            .cards
            .iter()
            .filter(|c| c.space.as_deref() == Some(space))
            .cloned()
            .collect();
        if cards.iter().any(|c| self.card_busy(c)) {
            return;
        }
        if !self.library.remove_session_group(space) {
            return;
        }
        for session in cards.iter().flat_map(|c| &c.sessions) {
            if let Some(tab) = self.live.get(&session.id).map(|l| l.tab) {
                self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            }
        }
        self.persist();
        cx.notify();
    }

    /// Removes all sidebar spaces, cards, open tabs, and saved appearance
    /// identity for a deleted Cloud Computer.
    pub fn remove_cloud_machine(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let removed = self.library.remove_cloud_machine(project_id);
        for session in removed.iter().flat_map(|c| &c.sessions) {
            if let Some(tab) = self.live.get(&session.id).map(|l| l.tab) {
                self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            }
        }
        self.persist();
        self.launcher.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// Hydrates cloud-persisted Cloud Machine appearances from `CloudCatalog`
    /// into the local identity cache so every device renders the same Logo & Banner,
    /// then sends the looks still waiting to be saved in the cloud.
    pub fn sync_cloud_appearances(
        &mut self,
        entries: &[po_client::cloud_access::catalog::CloudEntry],
        cx: &mut Context<Self>,
    ) {
        if self.library.sync_cloud_appearances(entries) {
            self.persist();
            self.launcher.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
        self.flush_appearances(cx);
    }

    /// Saves a computer identity locally without pushing a cloud `PUT /projects/{id}`
    /// (used when creation already persisted `appearance` on `POST /projects/`).
    pub fn set_computer_identity_local(
        &mut self,
        key: String,
        identity: crate::ui::components::ComputerIdentity,
        cx: &mut Context<Self>,
    ) {
        self.library.set_computer_identity(key, identity);
        self.persist();
        self.launcher.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// Updates a computer's visual identity locally (0ms optimistic) and, for
    /// Cloud Machines whose `shape`, `color`, or `banner` changed, queues the
    /// updated `ProjectAppearance` to be saved with `PUT /projects/{id}`
    /// (retried until the cloud takes it; see [`appearance_sync`]).
    pub fn set_computer_identity(
        &mut self,
        key: String,
        identity: crate::ui::components::ComputerIdentity,
        cx: &mut Context<Self>,
    ) {
        let prev_appearance = self
            .library
            .computer_identities
            .get(&key)
            .map(|existing| existing.to_cloud_appearance());
        let mut next_appearance = identity.to_cloud_appearance();
        let appearance_changed =
            key != "local" && prev_appearance.as_ref() != Some(&next_appearance);

        self.library.set_computer_identity(key.clone(), identity);
        self.persist();
        self.launcher.update(cx, |_, cx| cx.notify());
        cx.notify();

        if !appearance_changed {
            return;
        }
        let catalog = crate::features::cloud::global_catalog(cx);
        if let Some(existing_extra) = catalog
            .read(cx)
            .projects()
            .iter()
            .find(|entry| entry.id == key)
            .and_then(|entry| entry.appearance.as_ref())
            .map(|app| app.extra.clone())
        {
            next_appearance.extra = existing_extra;
        }
        self.queue_appearance(&key, cx);
        catalog.update(cx, |c, cx| {
            c.apply_appearance(&key, next_appearance, cx);
        });
    }

    pub fn move_card(
        &mut self,
        id: &str,
        place: Place,
        before: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.library.move_to(id, place, before) {
            self.persist();
            cx.notify();
        }
    }

    pub fn move_card_at(
        &mut self,
        id: &str,
        place: Place,
        placement: CardPlacement,
        cx: &mut Context<Self>,
    ) {
        if self.library.move_to_placement(id, place, placement) {
            self.persist();
            cx.notify();
        }
    }

    /// A new Space named `name` on `machine`, card `with` filed into it.
    pub fn new_space(
        &mut self,
        machine: Machine,
        name: String,
        with: Option<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let mut space = self.library.add_session_group(machine.clone(), name);
        if let Some(device) = machine.remote_id()
            && self.project_view(&machine).is_some()
        {
            let scoped = format!("host:{device}:{space}");
            if let Some(group) = self.library.spaces.iter_mut().find(|g| g.id == space) {
                group.id = scoped.clone();
            }
            space = scoped;
        }
        if let Some(id) = with {
            self.library.move_to(
                &id,
                Place {
                    machine,
                    space: Some(space.clone()),
                },
                None,
            );
        }
        self.persist();
        cx.notify();
        space
    }

    pub fn fold_session_group(&mut self, id: &str, folded: bool, cx: &mut Context<Self>) {
        if self.library.fold_session_group(id, folded) {
            self.persist();
        }
        cx.notify();
    }

    pub fn rename_session_group(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if self.library.rename_session_group(id, name) {
            self.persist();
        }
        cx.notify();
    }
}

#[cfg(feature = "dev-capture")]
impl Sessions {
    /// Reference data for the preset design sheet, separate from the split-pane fixture.
    pub(in crate::app) fn lab_preset(&mut self, cx: &mut Context<Self>) {
        let existing: std::collections::HashSet<_> =
            self.library.cards.iter().map(|c| c.id.clone()).collect();
        self.lab_fixture(cx);
        let now = crate::clock::now_ms();
        for c in self
            .library
            .cards
            .iter_mut()
            .filter(|c| !existing.contains(&c.id))
        {
            let Some(first) = c.sessions.first_mut() else {
                continue;
            };
            let age = match first.title.as_str() {
                "Compare with Rex sessions" => {
                    first.title = "Compare sidebar layouts".into();
                    12
                }
                "Sidebar rewrite" => {
                    c.name = None;
                    0
                }
                "Spaces data model" => 4,
                "Connect a PuppyOne project" => {
                    self.lab.insert(first.id.clone(), Mark::Waiting);
                    60
                }
                "Weekly report" => 180,
                "zsh ~" => 120,
                "Explain error E0502" => 2880,
                "Rename invoices in Downloads" => 1440,
                _ => continue,
            };
            first.updated_at_ms = Some(now - age * 60_000);
            c.sessions.truncate(1);
        }
        cx.notify();
    }
    /// Dev captures (`sidebar-fixture`): two Spaces and loose cards on
    /// several Agents, one card of three sessions side by side, some
    /// running, waiting or finished unseen. The saved sessions sleep;
    /// nothing is saved.
    pub(in crate::app) fn lab_fixture(&mut self, cx: &mut Context<Self>) {
        use crate::agent::contract::runtime::Runtime;
        self.loaded = false;
        let connect = self
            .library
            .add_session_group(Machine::Local, "connect-puppyone-project".into());
        let sidebar = self
            .library
            .add_session_group(Machine::Local, "puppy-two-sidebar".into());
        let lab_session = |title: &str, runtime: Option<Runtime>| {
            let mut session = Session::draft(None);
            session.title = title.into();
            session.saved = Some(match runtime {
                Some(runtime) => RetainedItem::Chat {
                    runtime: runtime.to_provider_id(),
                    thread: Some(format!("lab-{title}")),
                    runtime_id: Some(runtime.icon_key()),
                },
                None => RetainedItem::Terminal {
                    title: title.into(),
                    runtime: None,
                },
            });
            session
        };
        type LabCard<'a> = (
            Option<&'a String>,
            Option<&'a str>,
            Vec<(&'a str, Option<Runtime>, Option<Mark>)>,
        );
        let cards: [LabCard; 8] = [
            (
                None,
                None,
                vec![(
                    "Explain error E0502",
                    Some(Runtime::from_static("codex")),
                    None,
                )],
            ),
            (
                None,
                None,
                vec![(
                    "Rename invoices in Downloads",
                    Some(Runtime::from_static("claude")),
                    None,
                )],
            ),
            (
                None,
                None,
                vec![(
                    "Weekly report",
                    Some(Runtime::from_static("claude")),
                    Some(Mark::Unread),
                )],
            ),
            (Some(&connect), None, vec![("zsh ~", None, None)]),
            (
                Some(&connect),
                None,
                vec![(
                    "Connect a PuppyOne project",
                    Some(Runtime::from_static("claude")),
                    None,
                )],
            ),
            (
                Some(&sidebar),
                None,
                vec![(
                    "Compare with Rex sessions",
                    Some(Runtime::from_static("codex")),
                    Some(Mark::Unread),
                )],
            ),
            (
                Some(&sidebar),
                Some("Sidebar team"),
                vec![
                    (
                        "Sidebar rewrite",
                        Some(Runtime::from_static("claude")),
                        Some(Mark::Running),
                    ),
                    (
                        "Drag rows between Spaces",
                        Some(Runtime::from_static("codex")),
                        Some(Mark::Waiting),
                    ),
                    ("zsh ~/project/puppy-two", None, None),
                ],
            ),
            (
                Some(&sidebar),
                None,
                vec![("Spaces data model", Some(Runtime::from_static("pi")), None)],
            ),
        ];
        for (space, name, sessions) in cards {
            let mut sessions = sessions.into_iter().map(|(title, runtime, mark)| {
                let session = lab_session(title, runtime);
                if let Some(mark) = mark {
                    self.lab.insert(session.id.clone(), mark);
                }
                session
            });
            let mut card = Card::of(Machine::Local, space.cloned(), sessions.next().unwrap());
            for session in sessions {
                card.put(session, None);
            }
            card.name = name.map(str::to_owned);
            self.library.insert_first(card);
        }
        cx.notify();
    }

    /// Dev captures (`computers-panel:chat=…`): one chat on one computer.
    pub(in crate::app) fn lab_computer_chat(
        &mut self,
        machine: Machine,
        agent: &str,
        mark: &str,
        minutes: i64,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        use crate::agent::contract::runtime::Runtime;
        self.loaded = false;
        let runtime = match agent {
            "codex" => Runtime::from_static("codex"),
            _ => Runtime::from_static("claude"),
        };
        let mut session = match &machine {
            Machine::Cloud(project) => Session::cloud_draft(project),
            _ => Session::draft(None),
        };
        session.title = title.into();
        session.updated_at_ms = Some(crate::clock::now_ms() - minutes * 60_000);
        session.saved = Some(RetainedItem::Chat {
            runtime: runtime.to_provider_id(),
            thread: Some(format!("lab-{title}")),
            runtime_id: Some(runtime.icon_key()),
        });
        let mark = match mark {
            "waiting" => Some(Mark::Waiting),
            "running" => Some(Mark::Running),
            _ => None,
        };
        if let Some(mark) = mark {
            self.lab.insert(session.id.clone(), mark);
        }
        self.library.insert_first(Card::of(machine, None, session));
        cx.notify();
    }

    /// Dev captures (`chat-card-fixture:kyoto`): reconciles Cloud sessions with
    /// raw `[Slack · …]\n…` titles so offscreen captures verify both B1 (multiple
    /// thread cards + Slack badges + active blue dot) and B5 (prefix stripping).
    pub(in crate::app) fn lab_slack_cloud_cards(
        &mut self,
        project_id: &str,
        sessions: &[po_client::cloud_access::chat_metadata::Session],
        running_thread: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.loaded = false;
        self.library.reconcile_cloud_sessions(project_id, sessions);
        if let Some(running) = running_thread {
            for session in self
                .library
                .cards
                .iter()
                .flat_map(|c| &c.sessions)
                .filter(|s| s.cloud_project.as_deref() == Some(project_id))
            {
                if session.thread_id() == Some(running) {
                    self.lab.insert(session.id.clone(), Mark::Running);
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
impl Sessions {
    pub(in crate::app) fn reconcile_cloud_sessions_for_test(
        &mut self,
        project_id: &str,
        sessions: &[po_client::cloud_access::chat_metadata::Session],
        cx: &mut Context<Self>,
    ) {
        self.library.reconcile_cloud_sessions(project_id, sessions);
        cx.notify();
    }

    /// Cards in the order they show: their Space's name (none when loose)
    /// and their sessions' titles ("" for a new conversation).
    pub(in crate::app) fn cards_for_test(&self) -> Vec<(Option<String>, Vec<String>)> {
        let mut out = Vec::new();
        let named = |c: &Card| {
            let space = c
                .space
                .as_ref()
                .and_then(|s| self.library.space(s))
                .map(|s| s.name.clone());
            (space, c.sessions.iter().map(|x| x.title.clone()).collect())
        };
        for space in self.library.session_groups_of(&Machine::Local) {
            let place = Place {
                machine: Machine::Local,
                space: Some(space.id.clone()),
            };
            out.extend(self.library.rows(&place).map(named));
        }
        out.extend(self.library.rows(&Place::loose(Machine::Local)).map(named));
        out
    }
    /// Listed cards in the order they show: their Space's name (none when
    /// loose), their title, and whether they hold only new conversations.
    pub(in crate::app) fn rows_for_test(&self) -> Vec<(Option<String>, String, bool)> {
        let named = |c: &Card| {
            let space = c
                .space
                .as_ref()
                .and_then(|s| self.library.space(s))
                .map(|s| s.name.clone());
            (
                space,
                c.title().unwrap_or_default().to_owned(),
                c.is_draft(),
            )
        };
        let mut out = Vec::new();
        for space in self.library.session_groups_of(&Machine::Local) {
            let place = Place {
                machine: Machine::Local,
                space: Some(space.id.clone()),
            };
            out.extend(self.listed_rows(&place).iter().map(named));
        }
        out.extend(
            self.listed_rows(&Place::loose(Machine::Local))
                .iter()
                .map(named),
        );
        out
    }
    /// New conversations not sent yet (none of them listed).
    pub(in crate::app) fn unsent_for_test(&self) -> usize {
        self.library
            .cards
            .iter()
            .filter(|c| !self.listed(c))
            .map(|c| c.sessions.len())
            .sum()
    }
    pub(in crate::app) fn add_space_for_test(&mut self, name: &str) -> String {
        self.library.add_session_group(Machine::Local, name.into())
    }
    /// A card of one saved session that sleeps (no tab), first among the
    /// loose cards. Returns the card.
    pub(in crate::app) fn add_saved_session_for_test(
        &mut self,
        title: &str,
        folder: Option<PathBuf>,
    ) -> String {
        let mut session = Session::draft(folder);
        session.title = title.into();
        session.saved = Some(RetainedItem::Chat {
            runtime: crate::agent::contract::runtime::Runtime::from_static("codex")
                .to_provider_id(),
            thread: Some(format!("thread-{title}")),
            runtime_id: Some("codex".into()),
        });
        let card = Card::of(Machine::Local, None, session);
        let id = card.id.clone();
        self.library.insert_first(card);
        id
    }
    /// Re-saves card `card_id`'s sessions as plain shells.
    pub(in crate::app) fn make_terminal_for_test(&mut self, card_id: &str) {
        if let Some(card) = self.library.card_mut(card_id) {
            for session in &mut card.sessions {
                session.saved = Some(RetainedItem::Terminal {
                    title: session.title.clone(),
                    runtime: None,
                });
            }
        }
    }
    /// Re-saves card `card_id`'s sessions as chats of `runtime`.
    pub(in crate::app) fn set_runtime_for_test(
        &mut self,
        card_id: &str,
        runtime: crate::agent::contract::runtime::Runtime,
    ) {
        if let Some(card) = self.library.card_mut(card_id) {
            for session in &mut card.sessions {
                if let Some(RetainedItem::Chat {
                    runtime: saved,
                    runtime_id,
                    ..
                }) = session.saved.as_mut()
                {
                    *saved = runtime.to_provider_id();
                    *runtime_id = Some(runtime.icon_key());
                }
            }
        }
    }
    pub(in crate::app) fn mark_for_test(&mut self, card: &str, mark: Mark) {
        let session = self
            .library
            .cards
            .iter()
            .find(|c| c.id == card)
            .and_then(|c| c.sessions.first())
            .map(|s| s.id.clone());
        self.lab.extend(session.map(|id| (id, mark)));
    }
    pub(in crate::app) fn set_card_updated_at_for_test(&mut self, card_id: &str, ms: i64) {
        if let Some(card) = self.library.card_mut(card_id) {
            for session in &mut card.sessions {
                session.updated_at_ms = Some(ms);
            }
        }
    }
    pub(in crate::app) fn card_for_test(&self, title: &str) -> Option<String> {
        self.library
            .cards
            .iter()
            .find(|c| c.title() == Some(title))
            .map(|c| c.id.clone())
    }
    pub(in crate::app) fn shown_for_test(&self) -> Option<String> {
        self.shown().map(str::to_owned)
    }
    pub(in crate::app) fn show_for_test(
        &mut self,
        card: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_card(card, None, window, cx);
    }
    pub(in crate::app) fn move_for_test(
        &mut self,
        card: &str,
        space: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let place = Place {
            machine: Machine::Local,
            space,
        };
        self.move_card(card, place, None, cx);
    }
    pub(in crate::app) fn remove_for_test(&mut self, card: &str, cx: &mut Context<Self>) {
        self.remove_card(card, cx);
    }
    pub(in crate::app) fn remove_space_for_test(&mut self, space: &str, cx: &mut Context<Self>) {
        self.remove_session_group(space, cx);
    }
    /// Whether every session of card `card` runs in a tab.
    pub(in crate::app) fn is_open_for_test(&self, card: &str) -> bool {
        self.library
            .card(card)
            .is_some_and(|c| c.sessions.iter().all(|x| self.live.contains_key(&x.id)))
    }
    /// The tab running each session of card `card`, left to right.
    pub(in crate::app) fn tabs_for_test(&self, card: &str) -> Vec<Id> {
        self.library
            .card(card)
            .map(|c| {
                c.sessions
                    .iter()
                    .filter_map(|x| self.live.get(&x.id).map(|l| l.tab))
                    .collect()
            })
            .unwrap_or_default()
    }
    /// How the sessions of card `card` stand, left to right (`None` asleep).
    pub(in crate::app) fn states_for_test(&self, card: &str) -> Vec<Option<State>> {
        self.library
            .card(card)
            .map(|c| c.sessions.iter().map(|x| self.state(&x.id)).collect())
            .unwrap_or_default()
    }
    /// Seeds a persisted sleeping Cloud Card (as restored from disk on restart
    /// before its Cloud Machine has connected).
    pub(in crate::app) fn insert_saved_cloud_for_test(
        &mut self,
        project_id: &str,
        session_id: &str,
        title: &str,
    ) -> String {
        let mut session = Session::cloud_draft(project_id);
        session.title = title.into();
        session.saved = Some(RetainedItem::Chat {
            runtime: crate::agent::contract::runtime::Runtime::PUPPYONE.to_provider_id(),
            thread: Some(session_id.into()),
            runtime_id: Some(crate::features::cloud::agent_compute::built_in_agent()),
        });
        let card = Card::of(Machine::cloud(project_id), None, session);
        let id = card.id.clone();
        self.library.insert_first(card);
        id
    }
}

/// The session follows its tab: the Machine / local folder it works in, its
/// title and what it reopens as. Returns whether the session changed.
fn follow_tab(
    session: &mut Session,
    tab: &mut GlobalTab,
    home: &Path,
    allow_save_retained: bool,
) -> bool {
    let mut changed = false;
    let cloud_project = Machine::cloud_project_from_tab_root(&tab.root).map(str::to_owned);
    if session.cloud_project != cloud_project {
        session.cloud_project = cloud_project.clone();
        changed = true;
    }
    let remote_target =
        Machine::remote_target_from_tab_root(&tab.root).map(|(d, f)| (d.to_owned(), f.to_owned()));
    let remote_device = remote_target.as_ref().map(|(d, _)| d.clone());
    let remote_folder = remote_target.as_ref().map(|(_, f)| f.clone());
    if session.remote_device != remote_device {
        session.remote_device = remote_device;
        changed = true;
    }
    if session.remote_folder != remote_folder {
        session.remote_folder = remote_folder;
        changed = true;
    }
    let folder = (cloud_project.is_none() && remote_target.is_none() && tab.root != home)
        .then(|| tab.root.clone());
    if session.folder != folder {
        session.folder = folder;
        changed = true;
    }
    // Tab snapshots carry binding and layout state. Once a chat is bound,
    // only the Server directory or a confirmed rename updates its title.
    let same_chat = !changed
        && session.thread_id().is_some_and(|bound| {
            matches!(&tab.retained, Some(RetainedItem::Chat { thread, .. })
            if thread.as_deref().is_none_or(|id| id == bound))
        });
    if allow_save_retained
        && (!same_chat || session.title.is_empty())
        && tab.own_title
        && !tab.title.trim().is_empty()
        && session.title != tab.title
    {
        session.title = tab.title.clone();
        changed = true;
    }
    let saved = allow_save_retained
        .then_some(tab.retained.as_ref())
        .flatten()
        .filter(|item| match item {
            RetainedItem::Chat { thread, .. } => thread.is_some(),
            RetainedItem::Terminal { .. } | RetainedItem::Panel { .. } => true,
            RetainedItem::Launcher => false,
        });
    if let Some(item) = saved
        && !session.awaiting_remote_identity(item)
        && session.saved.as_ref() != Some(item)
    {
        session.saved = Some(item.clone());
        changed = true;
    }
    changed
}

fn store_key() -> PathBuf {
    PathBuf::from(library::STORE_KEY)
}
