//! `AuxiliaryWorkbenchLauncher` and `CloudAgentLauncher` with the
//! contributions they create from: the shell's [`AgentBenchHost`].
//!
//! Architecture:
//! - [`state`] — Pure domain state (`AgentSelection`, deterministic active
//!   Agent resolution across incremental discovery, `LauncherPageState`).
//! - [`attachments`] — Pre-launch Explorer/Finder drop, clipboard paste, attach
//!   menu, visual thumbnail shelf, and seeded handoff to active Agent Chat.
//! - [`composer`] — L1 hero prompt composer card and occluding Agent switcher
//!   popover built on `PopoverMenu` + `SurfaceFrame`.
//! - [`view`] — L1 stage layout composition (composer, discovery feedback,
//!   setup section, recent sessions, quiet utility footer).
//! - [`history`] — Cross-runtime History browser hosting and session restore.
mod attachments;
mod composer;
mod computers;
mod history;
#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/integration/po_app/app/agent_bench/tests.rs"]
mod integration_tests;
mod kernel;
#[cfg(feature = "dev-capture")]
mod lab;
mod local_catalog;
mod location;
mod machine_pool;
mod new_machine;
mod panels;
mod pending;
mod place;
mod provider_popover;
mod remote;
mod state;
mod view;
pub(in crate::app) use kernel::AgentCore;
pub(in crate::app) use machine_pool::{CloudFailure, ConnectionState as CloudConnectionState};
pub(in crate::app) use new_machine::{NewCloudMachine, NewCloudMachineEvent};
pub(crate) use place::this_machine_label;
pub(in crate::app) use state::LauncherSlot;
#[cfg(test)]
pub(crate) use view::HERO_COLUMN_MAX;

use crate::agent::contract::local_installation::{self as agents, Installation};
use crate::agent::contract::dto::RuntimeInspection;
use crate::features::agent_bench::{
    AgentBench, AgentBenchHost, AgentBenchItem, AgentBenchView, Id, ItemKind, LauncherContext,
    PendingCard, RetainedItem,
};
use crate::features::chat_session::computers::LauncherSubmission;
use crate::features::chat_session::{
    AgentSessionControl, AgentSessionControlId, HistoryBrowser, PickerEvent,
    SessionPickers, filter_launcher_inspection,
};
use crate::features::cloud::{CloudCatalog, hosted_installation};
use crate::features::desktop_agent::AgentChats;
use crate::features::local_agents::{
    AgentAccess, ModelBook, agent_chat_runtime_id, agent_model_book,
};
use crate::features::settings::{AgentRoutingPreferences, PreferencesStore};
use crate::features::terminal::TerminalItem;
use crate::ui::components::Icon;
use crate::ui::form_input::{InputEvent, PastedFiles, TextInput};
use crate::wake::Wake;
use po_client::application::computers::ConnectionTarget;
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use state::{
    AgentSelection, DraftTarget, LauncherPageState, launcher_placeholder, resolve_runtime_controls,
    route_patch_for_control,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// What the launcher asks of the window.
pub(crate) enum LauncherEvent {
    /// A hosted Agent run's changes were accepted (`onPublication`).
    CloudPublished,
    /// Create a fresh draft at an explicit, currently authorized peer path.
    SelectRemotePath {
        device: String,
        folder: String,
        authority: String,
        generation: u64,
    },
    /// Open a hosted Cloud Project from the ADE place picker.
    OpenCloudProject { project_id: String },
    /// Explicitly wake a Cloud Machine's Compute / Sandbox Plane in the
    /// background (e.g. cold prompt submission from a Control-Plane Hub).
    WakeCloudCompute { project_id: String, submit: bool },
    /// Return from a hosted Cloud Project to `This Mac` (or a chosen local
    /// folder) from the ADE place picker.
    SelectLocalFolder { root: PathBuf },
    /// Open the Cloud computer setup flow from the ADE place picker.
    SetupCloudComputer,
    /// Add/create a folder (project) on the Cloud computer.
    AddCloudFolder,
    /// Show the live provisioning status sheet for the currently creating Cloud Machine.
    ShowCreatingMachineStatus,
    /// Open Space livery settings directly from the ADE place tray or members popover.
    OpenSpaceLivery { space_id: Option<String> },
}
impl EventEmitter<LauncherEvent> for AgentBenchLauncher {}

/// A prompt sent to a cloud computer's CLI that is not signed in there yet.
/// The text stays in the composer (the person may keep editing it) and is
/// sent once the computer's Server runs the CLI.
struct PendingComputerSend {
    slot: LauncherSlot,
    group: Id,
    tab: Option<Id>,
    project_id: String,
    agent: String,
}

struct PendingCloudPrompt {
    slot: LauncherSlot,
    tab: Option<Id>,
    project_id: String,
    prompt: String,
    attachments: Vec<po_client::cloud_access::chat_metadata::CloudAttachment>,
    shared: bool,
}

pub(crate) struct AgentBenchLauncher {
    workbench: WeakEntity<AgentBench>,
    /// The Agent chat contribution: this window's Agent bridge and the
    /// projects' controllers.
    chats: AgentChats,
    /// Multi-machine Cloud Hub runtime pool (`Cold -> Connecting -> Live | Failed`)
    /// keeping multiple Cloud Machines warm concurrently across ADE & IDE views.
    pool: machine_pool::MachinePool,
    /// Cloud Machine `project_id` currently targeted by the active tab/composer
    /// (whether still connecting silently or already live in `pool`).
    active_cloud_target: Option<String>,
    /// Prompt + staged images submitted in ADE's blank chat composer while its
    /// target Cloud Machine was still connecting.
    pending_cloud_prompt: Option<PendingCloudPrompt>,
    /// A send waiting for its cloud computer's CLI to be signed in there.
    pending_computer_send: Option<PendingComputerSend>,
    /// Sign-in terminals open on cloud computers: (project, Agent, view).
    computer_sign_ins: Vec<(
        String,
        String,
        Entity<crate::features::terminal::TerminalView>,
    )>,
    /// Whether the next new task on a shared Team Cloud Computer starts locked
    /// (`visibility = "private"` / "Only me") instead of the default team-visible
    /// (`visibility = "project"`). Ignored on Personal Cloud Computers, which
    /// always create private tasks.
    hosted_locked: bool,
    installations: Vec<Installation>,
    local_catalog: local_catalog::LocalCatalog,
    /// Local agent ids hidden in Settings → Local Agents.
    hidden_agents: Vec<String>,
    observations: Vec<crate::platform::local_agent_setup::Observation>,
    scanning: bool,
    /// The running discovery refreshes evidence already shown.
    refreshing: bool,
    /// When the running discovery began (`useDelayedDiscoveryFeedback`).
    scan_started: Option<std::time::Instant>,
    discovery: Entity<crate::features::local_agents::Installations>,
    discovery_override: bool,
    /// Agents launch as chats; a row's menu runs its CLI in a terminal.
    chat_mode: bool,
    /// Launcher tabs showing the cross-runtime History browser.
    history: HashMap<Id, Entity<HistoryBrowser>>,
    /// Owner of `localAgents.*` and `agentRouting` (set by the shell).
    preferences: Option<Entity<PreferencesStore>>,
    /// Shared Cloud account catalog for the ADE place picker's Cloud computer
    /// group.
    cloud_catalog: Option<Entity<CloudCatalog>>,
    /// Projects in this login whose zero-VM-wake Chat
    /// Control Plane has already been auto-mounted from `CloudCatalog` so
    /// fresh devices discover hosted chats automatically.
    auto_synced_cloud_projects: HashSet<String>,
    /// Live human collaborator presence for the active Cloud Computer project.
    cloud_presence: Option<Entity<crate::features::cloud::CloudPresence>>,
    /// Weak handle to the ADE `Sessions` store so the place picker shares the
    /// exact same computer identities (name, shape, color) as the left sidebar.
    sessions: Option<WeakEntity<crate::app::sessions::Sessions>>,
    /// The launcher's `LocalAgentSetupSection` (created with the preferences).
    setup: Option<Entity<crate::features::local_agents::SetupSection>>,
    /// This window (`agent_presence::owner`).
    owner: String,
    /// A hosted Agent run's changes were accepted.
    cloud_published: Arc<AtomicBool>,
    wake: Wake,
    /// The shown project, as the workbench last reported it.
    shown: AgentBenchView,
    /// The launcher page whose setup section was last used.
    setup_slot: Option<LauncherSlot>,
    /// The Agent whose install the session menu of this page started: it is
    /// chosen there as soon as discovery finds it, unless the person chose
    /// another Agent meanwhile.
    install_follow: Option<(LauncherSlot, &'static str)>,
    /// An install the session menu asked for and was refused at once.
    install_refused: Option<(
        &'static str,
        crate::platform::local_agent_setup::activation::ErrorCode,
    )>,
    /// Single source of truth for the L1 launcher's selected Agent.
    selection: AgentSelection,
    /// Latest per-runtime routing preferences (`model`, `effort`, `mode`) kept
    /// converged with `PreferencesStore.state.agent_routing`.
    routing: AgentRoutingPreferences,
    /// `usePaymentsExperience()`: gates managed compute models for Built-in Agent.
    payments: bool,
    /// What each local Agent last offered (models, efforts, modes) and
    /// whether it needs a sign-in, shared by every window and kept on disk.
    /// The launcher reads it at once and warms just the selected local Agent.
    book: Entity<ModelBook>,
    /// Agents whose own sign-in the launcher opened in a terminal tab while
    /// they still need it: their card then only checks again.
    sign_in_opened: HashSet<String>,
    /// Per-tab launcher page state (composer input, popover, focus, scroll,
    /// launch error): strictly isolated per tab and dropped when closed.
    pages: HashMap<LauncherSlot, LauncherPageState>,
    /// Last successful choices per account and remote tab root, for this window only.
    remote_choices: HashMap<remote::RemoteKey, AgentRoutingPreferences>,
    /// Passive history watchers keyed by local project root (only active when
    /// the user already granted `chatHistoryDiscoveryEnabled`).
    recent_watches: HashMap<PathBuf, Box<dyn FnOnce()>>,
    /// Test-only runtime inspections keyed by canonical runtime id.
    #[cfg(test)]
    inspection_override: HashMap<String, RuntimeInspection>,
    /// Test-only: runtimes whose models the launcher asked the host for.
    #[cfg(test)]
    pub(super) model_checks: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelCheck {
    Startup,
    Menu,
    Refresh,
}

impl AgentBenchLauncher {
    pub fn new(
        workbench: WeakEntity<AgentBench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, rx) = Wake::channel();
        let discovery = crate::features::local_agents::installation_store(cx);
        cx.observe(&discovery, |s, _, cx| s.sync_inventory(cx))
            .detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| {
            s.sync_catalog_chat_planes(cx);
            cx.notify();
        })
        .detach();
        let spaces = crate::features::cloud::global_machines(cx);
        cx.observe(&spaces, |s, _, cx| {
            s.sync_cloud_hub_kinds(cx);
            cx.notify();
        })
        .detach();
        let computer_agents = crate::features::cloud::global_computer_agents(cx);
        cx.observe_in(&computer_agents, window, |s, _, window, cx| {
            s.flush_pending_computer_send(window, cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &computer_agents,
            window,
            |s, _, crate::features::cloud::OpenSignIn(sign_in), window, cx| {
                s.open_computer_sign_in(sign_in.clone(), window, cx);
            },
        )
        .detach();
        let local_server = crate::features::computers::local_server(cx);
        cx.observe(&local_server, |s, _, cx| s.prewarm_active_models(cx))
            .detach();
        let book = agent_model_book(cx);
        cx.observe(&book, |s, book, cx| {
            let book = book.read(cx);
            s.sign_in_opened.retain(|id| book.needs_sign_in(id));
            cx.notify();
        })
        .detach();
        let found = discovery.read(cx).inventory();
        let (scanning, refreshing) = {
            let discovery = discovery.read(cx);
            (discovery.scanning, discovery.refreshing)
        };
        cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this.update_in(cx, |s, _, cx| s.woke(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            workbench,
            chats: AgentChats::new(window.window_handle().window_id().as_u64()),
            pool: machine_pool::MachinePool::default(),
            active_cloud_target: None,
            pending_cloud_prompt: None,
            pending_computer_send: None,
            computer_sign_ins: Vec::new(),
            hosted_locked: false,
            installations: found.installations,
            local_catalog: Default::default(),
            hidden_agents: vec![],
            observations: found.observations,
            scanning,
            refreshing,
            scan_started: Some(std::time::Instant::now()),
            discovery,
            discovery_override: false,
            chat_mode: true,
            history: HashMap::new(),
            preferences: None,
            cloud_catalog: None,
            auto_synced_cloud_projects: HashSet::new(),
            cloud_presence: None,
            sessions: None,
            setup: None,
            owner: crate::features::agent_presence::owner(window),
            cloud_published: Default::default(),
            wake,
            shown: AgentBenchView::default(),
            setup_slot: None,
            install_follow: None,
            install_refused: None,
            selection: AgentSelection::default(),
            routing: AgentRoutingPreferences::default(),
            payments: false,
            book,
            sign_in_opened: HashSet::new(),
            pages: HashMap::new(),
            remote_choices: HashMap::new(),
            recent_watches: HashMap::new(),
            #[cfg(test)]
            inspection_override: HashMap::new(),
            #[cfg(test)]
            model_checks: Vec::new(),
        }
    }

    fn woke(&mut self, cx: &mut Context<Self>) {
        if self.cloud_published.swap(false, Ordering::SeqCst) {
            cx.emit(LauncherEvent::CloudPublished);
        }
        cx.notify();
    }

    fn sync_inventory(&mut self, cx: &mut Context<Self>) {
        if self.discovery_override {
            return;
        }
        let discovery = self.discovery.read(cx);
        if discovery.scanning && !self.scanning {
            self.scan_started = Some(std::time::Instant::now());
        }
        let rescanned = self.refreshing && !discovery.scanning && !discovery.failed;
        self.scanning = discovery.scanning;
        self.refreshing = discovery.refreshing;
        let found = discovery.inventory();
        self.installations = found.installations;
        self.observations = found.observations;
        if rescanned {
            self.load_local_catalog(true, cx);
        }
        self.follow_install(cx);
        self.prewarm_active_models(cx);
        self.sync_placeholders(cx);
        cx.notify();
    }

    /// Connects the shared `PreferencesStore`, hydrates `agent_routing`, and
    /// observes future loads / changes so the launcher never drifts from
    /// persisted routing or locale preferences.
    pub fn set_preference_store(
        &mut self,
        store: Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) {
        self.chats.set_preference_store(store.clone());
        self.sync_selection_from_store(&store, cx);
        // Observe the store for delayed disk loads, history permission grants,
        // routing updates, and locale switches.
        cx.observe(&store, |s, store, cx| {
            s.sync_selection_from_store(&store, cx);
            s.sync_history(cx);
            s.sync_launcher_context(cx);
            s.sync_placeholders(cx);
        })
        .detach();
        self.preferences = Some(store);
        self.setup = None;
        self.sync_launcher_context(cx);
        self.sync_placeholders(cx);
    }

    /// Connects the shared `CloudCatalog` so the ADE place picker can list
    /// ready Cloud computer folders and stay live as Cloud state changes.
    pub fn set_cloud_catalog(&mut self, catalog: Entity<CloudCatalog>, cx: &mut Context<Self>) {
        cx.observe(&catalog, |s, _, cx| {
            s.sync_cloud_hub_kinds(cx);
            s.sync_catalog_chat_planes(cx);
            cx.notify();
        })
        .detach();
        self.cloud_catalog = Some(catalog);
        self.sync_cloud_hub_kinds(cx);
        self.sync_catalog_chat_planes(cx);
        cx.notify();
    }

    /// Auto-mounts lightweight Chat Control Plane Hubs (zero VM wake) once per
    /// signed-in session for Cloud Machines listed in `CloudCatalog` while in
    /// ADE / Agent View, so fresh devices automatically discover the hosted
    /// Built-in chats (a computer's CLI chats live on its Server).
    pub(crate) fn sync_catalog_chat_planes(&mut self, cx: &mut Context<Self>) {
        if !self
            .workbench
            .upgrade()
            .is_some_and(|w| w.read(cx).is_global_tabs())
        {
            return;
        }
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return;
        };
        let Some(catalog_entity) = self.cloud_catalog.clone() else {
            return;
        };
        let to_sync = {
            let catalog = catalog_entity.read(cx);
            let candidates: Vec<_> = catalog.projects().iter()
                .filter(|entry| !catalog.is_creating(&entry.id))
                .map(|entry| {
                    let key = po_client::application::account::project_key(&binding, &entry.id);
                    (entry.id.clone(), key)
                })
                .collect();
            let listed: HashSet<_> = candidates.iter().map(|(_, key)| key).collect();
            self.auto_synced_cloud_projects.retain(|key| listed.contains(key));
            candidates.into_iter()
                .filter(|(_, key)| !self.auto_synced_cloud_projects.contains(key))
                .take(12)
                .collect::<Vec<_>>()
        };
        for (project_id, key) in to_sync {
            self.auto_synced_cloud_projects.insert(key);
            self.ensure_cloud_chat_plane(&project_id, cx);
        }
    }

    /// Connects the window's `CloudPresence` so the ADE Cloud Computer place
    /// tray renders collaborating Space human members and live activity.
    pub fn set_cloud_presence(
        &mut self,
        presence: Entity<crate::features::cloud::CloudPresence>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&presence, |_, _, cx| cx.notify()).detach();
        self.cloud_presence = Some(presence);
        cx.notify();
    }

    /// Connects the ADE `Sessions` store so computer icons & custom names stay
    /// live-synced with the left sidebar (pushed from `Sessions` when identities
    /// load or change, avoiding a mutual `observe` cycle).
    pub(in crate::app) fn set_sessions(
        &mut self,
        sessions: Entity<crate::app::sessions::Sessions>,
        cx: &mut Context<Self>,
    ) {
        self.sessions = Some(sessions.downgrade());
        cx.notify();
    }

    /// Keeps `selection` and `PreferencesStore.state.agent_routing` converged:
    /// if the user explicitly picked an Agent before disk hydration completed,
    /// flush that pick to storage once loaded; otherwise follow the store.
    fn sync_selection_from_store(
        &mut self,
        store: &Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) {
        let (loaded, routing) = {
            let s = store.read(cx);
            (s.loaded, s.state.agent_routing.clone())
        };
        if !loaded {
            return;
        }
        if let Some(pending) = self.selection.take_pending_persist() {
            store.update(cx, |store, cx| {
                store.change(
                    |p| p.agent_routing = p.agent_routing.select_runtime(Some(&pending)),
                    cx,
                )
            });
            self.routing = store.read(cx).state.agent_routing.clone();
            return;
        }
        let route_changed = self.routing != routing;
        self.routing = routing.clone();
        let selection_changed = self.selection.sync_preferences(&routing);
        if selection_changed {
            self.sync_placeholders(cx);
        }
        if selection_changed || route_changed {
            cx.notify();
        }
    }

    /// Hidden local Agents, routing and Payments reach the launcher and
    /// every open chat.
    pub fn set_preferences(
        &mut self,
        hidden: Vec<String>,
        routing: AgentRoutingPreferences,
        payments: bool,
        cx: &mut Context<Self>,
    ) {
        let hidden_changed = self.hidden_agents != hidden;
        let routing_changed = self.routing != routing || self.payments != payments;
        self.hidden_agents = hidden.clone();
        self.routing = routing.clone();
        self.payments = payments;
        let selection_changed = self.selection.sync_preferences(&routing);
        let chats_changed = self.chats.set_preferences(hidden, routing, payments, cx);
        if hidden_changed || selection_changed {
            self.sync_placeholders(cx);
        }
        if hidden_changed || selection_changed || routing_changed || chats_changed {
            cx.notify();
        }
    }

    /// Model connections changed: every chat rereads them, and the next time
    /// a session menu opens it reads its Agent's models again.
    pub fn reload_model_connections(&mut self, cx: &mut Context<Self>) {
        self.chats.reload_model_connections(cx);
        self.book.update(cx, |book, cx| book.mark_stale(cx));
    }

    /// Filters all synthetic machine roots out of the local Agent engine's
    /// authorized filesystem roots.
    fn local_only_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
        roots
            .into_iter()
            .filter(|r| ConnectionTarget::from_tab_root(r).is_local())
            .collect()
    }

    fn sync_local_roots(&mut self, roots: Vec<PathBuf>) {
        let local = Self::local_only_roots(roots);
        if self.shown.roots != local {
            if self
                .local_catalog
                .root
                .as_ref()
                .is_some_and(|root| !local.contains(root))
            {
                self.local_catalog = Default::default();
            }
            self.shown.roots = local.clone();
            self.chats.set_roots(local);
        }
    }

    /// Cloud Machine `project_id` targeted by launcher `(slot, root)`:
    /// - In ADE global-tabs mode: derived from this tab's synthetic Cloud root
    ///   or `pages[slot].target`.
    /// - In IDE isolated mode: `self.pool.isolated_project()`.
    pub(super) fn slot_cloud_project(
        &self,
        slot: LauncherSlot,
        root: Option<&std::path::Path>,
    ) -> Option<String> {
        if self.is_remote_slot(slot, root) {
            return None;
        }
        if let Some(id) = root.and_then(ConnectionTarget::cloud_project_from_tab_root) {
            return Some(id.to_owned());
        }
        if let Some(id) = self.pages.get(&slot).and_then(|p| p.target.cloud_id()) {
            return Some(id.to_owned());
        }
        self.pool.isolated_project()
    }

    fn draft_root(&self, slot: LauncherSlot, cx: &App) -> Option<PathBuf> {
        if let LauncherSlot::Tab(id) = slot
            && let Some(bench) = self.workbench.upgrade()
            && let Some(root) = bench.read(cx).tab_root(id)
        {
            return Some(root.clone());
        }
        self.shown.root.clone()
    }

    pub(super) fn is_slot_cloud(&self, slot: LauncherSlot, root: Option<&std::path::Path>) -> bool {
        self.slot_cloud_project(slot, root).is_some()
    }

    /// Ensures the zero-latency Chat Control Plane (`Hub`) is mounted in
    /// `MachinePool` for `project_id` without waking compute/sandbox.
    ///
    /// Returns `true` when the Control-Plane `Hub` is ready (instant for any
    /// signed-in account), or `false` if Cloud account credentials are not
    /// available yet.
    pub(crate) fn ensure_cloud_chat_plane(
        &mut self,
        project_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pool.has_chat_plane(project_id) {
            use crate::features::cloud::agent_compute::store::computer_observation;
            if computer_observation(cx, project_id).is_some_and(|agent| agent.observation_stale()) {
                crate::features::cloud::global_computer_agents(cx)
                    .update(cx, |store, cx| store.probe_status(project_id, cx));
            }
            return true;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return false;
        };
        let Some(target) = po_client::cloud_access::chat_metadata::AgentTarget::control_plane(
            broker,
            binding,
            project_id.to_owned(),
        ) else {
            return false;
        };
        let (_, created) = self.pool.register_control_plane(&target);
        let team = self.is_team_cloud_project(project_id, cx);
        self.pool.set_team_machine(project_id, team);
        if created {
            crate::features::cloud::global_computer_agents(cx)
                .update(cx, |s, cx| s.probe_status(project_id, cx));
        }
        true
    }

    /// Transitions `project_id`'s Compute Plane into `Connecting` (`Waking`)
    /// without disturbing the active Chat Control Plane or blank launcher.
    #[cfg(test)]
    pub(crate) fn begin_cloud_compute_wake(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if !self.pool.is_live(project_id) && !self.pool.is_connecting(project_id) {
            self.pool.begin_connect(project_id);
            cx.notify();
        }
    }

    pub(in crate::app) fn sync_cloud_attempts(
        &mut self,
        tasks: &[(String, u64)],
        cx: &mut Context<Self>,
    ) {
        if self.pool.reconcile_attempts(tasks) {
            if self.pending_cloud_prompt.as_ref().is_some_and(|p| {
                !self.pool.is_connecting(&p.project_id) && !self.pool.is_live(&p.project_id)
            }) {
                self.pending_cloud_prompt = None;
            }
            cx.notify();
        }
    }

    pub(in crate::app) fn accepts_cloud_attempt(&self, id: &str, attempt: u64) -> bool {
        self.pool.accepts(id, attempt)
    }

    /// Resets `project_id`'s Compute Plane back to `Cold` (`Sleeping`) and
    /// clears its stale `workbench_id` when a Cloud workspace lease is lost or
    /// reclaimed after idle sleep, keeping the Chat Control Plane uninterrupted
    /// so the next `TypingIntent` pre-warms cleanly.
    pub(crate) fn mark_cloud_compute_sleeping(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.pool.mark_compute_sleeping(project_id) {
            cx.notify();
        }
    }

    /// Points the active blank launcher tab in ADE View at `project_id` in
    /// place — zero tab teardown, zero `TextInput` rebuild.
    pub(crate) fn begin_cloud_switch(&mut self, project_id: String, cx: &mut Context<Self>) {
        self.ensure_cloud_chat_plane(&project_id, cx);
        self.active_cloud_target = Some(project_id.clone());
        if let Some(workbench) = self.workbench.upgrade()
            && workbench.read(cx).is_global_tabs()
            && let Some((group, tab)) = workbench.read(cx).active_blank_launcher()
            && self.remote_draft(LauncherSlot::Tab(tab)).is_none()
        {
            let slot = LauncherSlot::of(group, Some(tab));
            self.page_mut(slot, cx).set_target(DraftTarget::Cloud(project_id.clone()));
            let cloud_root = ConnectionTarget::cloud_tab_root(&project_id);
            workbench.update(cx, |wb, cx| {
                wb.set_launcher_root(tab, cloud_root, cx);
            });
        }
        self.sync_placeholders(cx);
        cx.notify();
    }

    /// Asks the window to retry
    /// opening the Cloud Machine from an inline pending-card recovery button.
    pub(super) fn request_cloud_retry(&mut self, project_id: String, cx: &mut Context<Self>) {
        self.active_cloud_target = Some(project_id.clone());
        cx.emit(LauncherEvent::OpenCloudProject { project_id });
        cx.notify();
    }

    /// A failed prewarm belongs to this machine, not a navigation or a submitted draft.
    pub(crate) fn fail_cloud_prewarm(
        &mut self,
        project_id: &str,
        reason: CloudFailure,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.pool.is_connecting(project_id) {
            return false;
        }
        self.mark_cloud_failure(project_id, reason);
        cx.notify();
        true
    }

    fn mark_cloud_failure(&mut self, project_id: &str, reason: CloudFailure) {
        self.pool.mark_failed(project_id, reason);
        // Keep the composer intact, but a later wake must not flush the rejected send.
        if self
            .pending_cloud_prompt
            .as_ref()
            .is_some_and(|pending| pending.project_id == project_id)
        {
            self.pending_cloud_prompt = None;
        }
    }

    /// Marks `project_id` as failed in `MachinePool` and rolls back optimistic
    /// targeting if the active composer was waiting on `project_id`.
    pub(crate) fn fail_cloud_switch(
        &mut self,
        project_id: &str,
        reason: CloudFailure,
        cx: &mut Context<Self>,
    ) {
        self.mark_cloud_failure(project_id, reason);
        if self.active_cloud_target.as_deref() == Some(project_id)
            && !self.pool.is_live(project_id)
            && !self.pool.has_chat_plane(project_id)
        {
            self.revert_cloud_draft_to_local(project_id, cx);
        }
        self.sync_placeholders(cx);
        cx.notify();
    }

    /// Clears any in-flight optimistic Cloud connection (e.g. when a switch is
    /// refused before starting or cancelled). Never tears down already-`Live`
    /// Cloud Machines in `MachinePool`.
    pub(crate) fn clear_pending_cloud(&mut self, cx: &mut Context<Self>) {
        self.pending_cloud_prompt = None;
        if let Some(active) = self.active_cloud_target.clone()
            && !self.pool.is_live(&active)
        {
            self.revert_cloud_draft_to_local(&active, cx);
        }
        self.sync_placeholders(cx);
        cx.notify();
    }

    fn revert_cloud_draft_to_local(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let home = crate::platform::paths::home_dir();
        if self.active_cloud_target.as_deref() == Some(project_id) {
            self.active_cloud_target = None;
        }
        for page in self.pages.values_mut() {
            if page.target.cloud_id() == Some(project_id) {
                page.set_target(DraftTarget::Local);
            }
        }
        if let Some(workbench) = self.workbench.upgrade()
            && workbench.read(cx).is_global_tabs()
        {
            let cloud_root = ConnectionTarget::cloud_tab_root(project_id);
            let tabs_to_revert: Vec<Id> = workbench
                .read(cx)
                .global_tabs(cx)
                .into_iter()
                .filter(|t| t.launcher && t.root == cloud_root)
                .map(|t| t.tab)
                .collect();
            if !tabs_to_revert.is_empty() {
                workbench.update(cx, |wb, cx| {
                    for tab in tabs_to_revert {
                        wb.set_launcher_root(tab, home.clone(), cx);
                    }
                });
            }
        }
    }

    /// `slot` holds a send waiting for `project_id`'s cloud CLI to be ready.
    pub(super) fn has_pending_computer_send(&self, slot: LauncherSlot, project_id: &str) -> bool {
        self.pending_computer_send
            .as_ref()
            .is_some_and(|p| p.slot == slot && p.project_id == project_id)
    }

    /// Sends the waiting prompt once the computer's Server runs its CLI; drops
    /// it if the person chose another Agent on that computer meanwhile.
    fn flush_pending_computer_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_computer_send.as_ref() else {
            return;
        };
        let store = crate::features::cloud::global_computer_agents(cx);
        let store = store.read(cx);
        if store.selected_agent(&pending.project_id).as_deref() != Some(pending.agent.as_str()) {
            self.pending_computer_send = None;
            return;
        }
        if store.readiness(&pending.project_id, &pending.agent)
            != crate::features::cloud::agent_compute::Readiness::Ready
        {
            return;
        }
        let Some(pending) = self.pending_computer_send.take() else {
            return;
        };
        self.submit_hero(pending.slot, pending.group, pending.tab, window, cx);
    }

    /// This window shows `project_id`'s cloud computer.
    fn shows_cloud_project(&self, project_id: &str) -> bool {
        self.active_cloud_target.as_deref() == Some(project_id)
            || self.pool.isolated_project().as_deref() == Some(project_id)
    }

    /// Both peer and VM sign-ins use the target's fixed Agent launcher.
    /// The Server validates the executable and the folder grant on each open.
    fn place_server_sign_in(
        &self,
        target: crate::features::computers::Target,
        agent: &str,
        tab_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::features::terminal::TerminalView>> {
        let workbench = self.workbench.upgrade()?;
        let group = workbench.read(cx).active_group_id()?;
        let launcher = po_client::server_access::protocol::sign_in_launcher(agent);
        let title = target.computer_name.clone();
        let id = workbench.update(cx, |w, cx| w.new_launcher_tab(group, cx))?;
        if workbench.read(cx).is_global_tabs() {
            workbench.update(cx, |w, cx| w.set_tab_root(id, tab_root, cx));
        }
        let view = crate::features::computers::remote_terminal(target, launcher, true, window, cx);
        let runtime = crate::features::cloud::agent_compute::agent_runtime(agent);
        let item: Rc<dyn AgentBenchItem> =
            Rc::new(TerminalItem::remote(view.clone(), title, runtime));
        workbench.update(cx, |w, cx| w.place(group, Some(id), item, cx))?;
        Some(view)
    }

    /// Opens a CLI's sign-in in a terminal tab running on its cloud
    /// computer (as a local Agent's sign-in opens in a terminal here). When
    /// the sign-in ends there, the computer's Server is asked again.
    fn open_computer_sign_in(
        &mut self,
        sign_in: crate::features::cloud::agent_compute::SignIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows_cloud_project(&sign_in.project) {
            return;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let Some(servers) = crate::features::computers::account_connections(cx) else {
            return;
        };
        let is_global = workbench.read(cx).is_global_tabs();
        let tab_root = if is_global {
            ConnectionTarget::cloud_tab_root(&sign_in.project)
        } else {
            let Some(root) = self
                .pool
                .isolated_root_for(&sign_in.project)
                .or_else(|| workbench.read(cx).root().cloned())
            else {
                return;
            };
            root
        };
        let target = crate::features::computers::Target {
            servers,
            device: sign_in.endpoint.device_id.clone(),
            folder: sign_in.endpoint.folder_id.clone(),
            computer_name: sign_in.endpoint.name.clone(),
            capabilities: vec!["folder.agent".into()],
        };
        let Some(view) = self.place_server_sign_in(target, &sign_in.agent, tab_root, window, cx)
        else {
            return;
        };
        let project = sign_in.project.clone();
        let agent = sign_in.agent.clone();
        cx.observe(&view, move |s, view, cx| {
            if view.read(cx).running {
                return;
            }
            let before = s.computer_sign_ins.len();
            s.computer_sign_ins.retain(|(_, _, v)| v != &view);
            if s.computer_sign_ins.len() != before {
                crate::features::cloud::global_computer_agents(cx)
                    .update(cx, |a, cx| a.sign_in_ended(&project, &agent, cx));
            }
        })
        .detach();
        self.computer_sign_ins
            .push((sign_in.project, sign_in.agent, view));
        cx.notify();
    }

    /// Dispatches a prompt that was submitted while `project_id` was still
    /// finishing its silent background connection.
    pub(crate) fn flush_pending_cloud_prompt(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending_cloud_prompt.take() else {
            return;
        };
        if pending.project_id != project_id || !self.pool.is_live(project_id) {
            return;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let target_slot = pending
            .tab
            .and_then(|t| workbench.read(cx).group_of(t).map(|g| (g, Some(t))))
            .or_else(|| workbench.update(cx, |w, cx| w.prepare_launch_slot(cx)));
        let Some((group, tab)) = target_slot else {
            return;
        };
        self.clear_notice(pending.slot);
        self.launch_hosted_with_prompt(
            project_id,
            group,
            tab,
            pending.prompt,
            pending.attachments,
            pending.shared,
            window,
            cx,
        );
    }

    /// Registers a connected Cloud Machine in `MachinePool` for ADE View without
    /// leaving the unified global container or rebuilding any blank composer.
    pub(crate) fn register_cloud_machine(
        &mut self,
        target: po_client::cloud_access::chat_metadata::AgentTarget,
        cx: &mut Context<Self>,
    ) {
        let project_id = target.project.clone();
        self.pool.mark_live(&target);
        let team = self.is_team_cloud_project(&project_id, cx);
        self.pool.set_team_machine(&project_id, team);
        // ADE View lists Cloud Computer Server sessions directly in the left sidebar.
        crate::features::cloud::global_computer_agents(cx)
            .update(cx, |s, cx| s.probe_status(&project_id, cx));
        if self.active_cloud_target.as_deref() == Some(project_id.as_str()) {
            self.sync_placeholders(cx);
        }
        cx.notify();
    }

    /// Authorizes a local workspace root in ADE View without disturbing active
    /// Cloud Machine tabs or warm Hubs in `MachinePool`.
    pub(crate) fn ensure_local_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        if !workbench.read(cx).is_global_tabs() {
            self.show_local(root, cx);
            return;
        }
        let roots = workbench.update(cx, |w, cx| {
            w.show(root.clone(), cx);
            w.open_roots()
        });
        let mut roots = roots;
        if !roots.contains(&root) {
            roots.push(root);
            roots.sort();
        }
        self.sync_local_roots(roots);
        cx.notify();
    }

    /// Drops a single deleted Cloud Computer from `MachinePool` and closes or
    /// re-homes any open tabs/drafts targeting it without disturbing other
    /// warm Cloud Computers.
    pub(crate) fn forget_cloud_machine(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let was_active_target = self.active_cloud_target.as_deref() == Some(project_id)
            || self.pool.isolated_project().as_deref() == Some(project_id);
        self.pool.forget(project_id);
        if self.active_cloud_target.as_deref() == Some(project_id) {
            self.active_cloud_target = None;
        }
        if self
            .pending_cloud_prompt
            .as_ref()
            .is_some_and(|p| p.project_id == project_id)
        {
            self.pending_cloud_prompt = None;
        }
        if self
            .pending_computer_send
            .as_ref()
            .is_some_and(|p| p.project_id == project_id)
        {
            self.pending_computer_send = None;
        }
        for page in self.pages.values_mut() {
            if matches!(&page.target, DraftTarget::Cloud(id) if id == project_id) {
                page.set_target(DraftTarget::Local);
                page.members_popover_open = false;
            }
        }
        let home = crate::platform::paths::home_dir();
        if let Some(workbench) = self.workbench.upgrade() {
            if workbench.read(cx).is_global_tabs() {
                let dead_tabs: Vec<(Id, bool)> = workbench
                    .read(cx)
                    .global_tabs(cx)
                    .into_iter()
                    .filter(|t| {
                        ConnectionTarget::cloud_project_from_tab_root(&t.root) == Some(project_id)
                    })
                    .map(|t| (t.tab, t.launcher))
                    .collect();
                if !dead_tabs.is_empty() {
                    workbench.update(cx, |wb, cx| {
                        for (tab, is_launcher) in dead_tabs {
                            if is_launcher {
                                wb.set_launcher_root(tab, home.clone(), cx);
                            } else {
                                wb.close_tab(tab, cx);
                            }
                        }
                    });
                }
            } else if was_active_target {
                self.show_with_mode(home, false, cx);
            }
        }
        self.sync_placeholders(cx);
        cx.notify();
    }

    /// Revokes every Cloud Hub in `MachinePool` (called on sign-out or account
    /// switch) and closes any open Cloud tabs in `AgentBench`.
    pub(crate) fn clear_cloud_pool(&mut self, cx: &mut Context<Self>) {
        let was_cloud = self.is_cloud_target() || !self.pool.warm_projects().is_empty();
        self.pool.clear_all();
        self.remote_choices.clear();
        self.pages
            .retain(|_, page| !matches!(page.target, DraftTarget::Remote(_)));
        self.auto_synced_cloud_projects.clear();
        crate::features::cloud::global_computer_agents(cx).update(cx, |s, cx| s.clear_all(cx));
        self.active_cloud_target = None;
        self.pending_cloud_prompt = None;
        for page in self.pages.values_mut() {
            page.set_target(DraftTarget::Local);
        }
        let home = crate::platform::paths::home_dir();
        if let Some(workbench) = self.workbench.upgrade() {
            if workbench.read(cx).is_global_tabs() {
                let cloud_tabs: Vec<(Id, bool)> = workbench
                    .read(cx)
                    .global_tabs(cx)
                    .into_iter()
                    .filter(|t| !ConnectionTarget::from_tab_root(&t.root).is_local())
                    .map(|t| {
                        (
                            t.tab,
                            t.launcher
                                && ConnectionTarget::cloud_project_from_tab_root(&t.root).is_some(),
                        )
                    })
                    .collect();
                workbench.update(cx, |wb, cx| {
                    for (tab, is_launcher) in cloud_tabs {
                        if is_launcher {
                            wb.set_launcher_root(tab, home.clone(), cx);
                        } else {
                            wb.close_tab(tab, cx);
                        }
                    }
                    wb.show(home.clone(), cx);
                });
            } else if was_cloud {
                self.show_with_mode(home, false, cx);
                return;
            }
        }
        if was_cloud {
            self.sync_placeholders(cx);
            cx.notify();
        }
    }

    /// A local folder's workbench: this machine's Agents and terminals.
    /// In ADE global-tabs mode, switches focus cleanly back to local work while
    /// keeping warm Cloud Hubs hot in `MachinePool`.
    pub fn show_local(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let was_cloud = self.is_cloud_target();
        let was_isolated = self.pool.is_isolated_hosted();
        self.pool.close_isolated();
        self.active_cloud_target = None;
        self.pending_cloud_prompt = None;
        let is_global = self
            .workbench
            .upgrade()
            .is_some_and(|w| w.read(cx).is_global_tabs());
        if is_global {
            if let Some(workbench) = self.workbench.upgrade() {
                let (active_blank, roots) = workbench.update(cx, |w, cx| {
                    w.show(root.clone(), cx);
                    (w.active_blank_launcher(), w.open_roots())
                });
                if let Some((group, tab)) = active_blank
                    && self.remote_draft(LauncherSlot::Tab(tab)).is_none()
                {
                    let slot = LauncherSlot::of(group, Some(tab));
                    if let Some(page) = self.pages.get_mut(&slot) {
                        page.set_target(DraftTarget::Local);
                    }
                    workbench.update(cx, |wb, cx| {
                        wb.set_launcher_root(tab, root.clone(), cx);
                    });
                }
                self.shown.root = Some(root);
                self.sync_local_roots(roots);
            } else {
                self.shown.root = Some(root);
            }
            if was_cloud || was_isolated {
                self.sync_placeholders(cx);
            }
            self.sync_launcher_context(cx);
            cx.notify();
            return;
        }
        if !was_isolated && self.shown.root.as_ref() == Some(&root) {
            if let Some(workbench) = self.workbench.upgrade()
                && workbench.read(cx).root() != Some(&root)
            {
                let roots = workbench.update(cx, |w, cx| {
                    w.show(root, cx);
                    w.open_roots()
                });
                self.sync_local_roots(roots);
            }
            if was_cloud {
                self.sync_placeholders(cx);
                cx.notify();
            }
            self.sync_launcher_context(cx);
            return;
        }
        self.show_with_mode(root, false, cx);
    }

    /// Attaches a live Cloud [`crate::workspace::Workspace`] handle to
    /// `MachinePool` so Channel 2 inline/viewed images work in Cloud chats.
    pub fn attach_cloud_workspace(
        &mut self,
        project_id: &str,
        workspace: Arc<crate::workspace::Workspace>,
        cx: &mut Context<Self>,
    ) {
        self.pool.attach_workspace(project_id, workspace, cx);
    }

    /// The hosted Project's Agent (`useCloudAgentWorkspace`).
    ///
    /// - In ADE View (`global_tabs == true`): registers the Hub into `MachinePool`
    ///   without leaving the unified global container or rebuilding any composer.
    /// - In IDE View (`global_tabs == false`): registers the Hub into `MachinePool`
    ///   and attaches the project's isolated right-sidebar container.
    pub fn show_hosted(
        &mut self,
        target: po_client::cloud_access::chat_metadata::AgentTarget,
        cx: &mut Context<Self>,
    ) {
        let project_id = target.project.clone();
        let isolated_root = self.pool.mark_live(&target);
        let team = self.is_team_cloud_project(&project_id, cx);
        self.pool.set_team_machine(&project_id, team);
        let is_global = self
            .workbench
            .upgrade()
            .is_some_and(|w| w.read(cx).is_global_tabs());
        if is_global {
            self.pool.close_isolated();
            crate::features::cloud::global_computer_agents(cx)
                .update(cx, |s, cx| s.probe_status(&project_id, cx));
            let home = crate::platform::paths::home_dir();
            if let Some(workbench) = self.workbench.upgrade() {
                workbench.update(cx, |w, cx| w.show(home, cx));
            }
            self.sync_placeholders(cx);
            cx.notify();
            return;
        }
        self.pool.focus_isolated(&project_id);
        self.active_cloud_target = Some(project_id);
        self.show_with_mode(isolated_root, true, cx);
    }

    /// Registers a test Cloud Project directly in `MachinePool` (unit tests).
    #[cfg(test)]
    pub(super) fn open_cloud_project_for_test(&mut self, project_id: &str) {
        self.active_cloud_target = Some(project_id.to_owned());
        self.pool.register_test_project(project_id);
    }

    /// A Cloud Computer conversation a link names (`?session=`): opens it in a
    /// tab on the computer's PuppyOne Server.
    pub fn open_hosted_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.hosted_project() else {
            return;
        };
        self.open_hosted_session_on(project_id, id, window, cx);
    }

    /// Resolves and opens a Cloud Computer conversation `id` on `project_id`'s
    /// Server over Channel 1; unknown or unauthorized sessions open no tab.
    pub fn open_hosted_session_on(
        &mut self,
        project_id: String,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::agent::contract::session_port::RunSource as _;
        use crate::features::cloud::agent_compute::{
            self, AgentChoice, built_in_agent, global_computer_agents,
        };

        if !self.pool.has_chat_plane(&project_id) {
            return;
        }
        let store = global_computer_agents(cx);
        let choice = AgentChoice {
            agent: built_in_agent(),
            model: None,
            effort: None,
        };
        let Ok(port) = agent_compute::store::computer_port(&store, &project_id, choice, cx) else {
            return;
        };
        let (found, resolved) = async_channel::bounded(1);
        let (wake, check_id) = (self.wake.clone(), id.clone());
        std::thread::spawn(move || {
            let exists = port.get_runs(&check_id).is_ok_and(|runs| !runs.is_empty());
            let _ = found.send_blocking(exists);
            wake.notify();
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(true) = resolved.recv().await {
                let _ = this.update_in(cx, |l, window, cx| {
                    if l.pool.has_chat_plane(&project_id) {
                        l.place_hosted_session(&project_id, &id, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn place_hosted_session(
        &mut self,
        project_id: &str,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let is_global = workbench.read(cx).is_global_tabs();
        let tab_root = if is_global {
            ConnectionTarget::cloud_tab_root(project_id)
        } else {
            let Some(root) = self
                .pool
                .isolated_root_for(project_id)
                .or_else(|| workbench.read(cx).root().cloned())
            else {
                return;
            };
            root
        };
        if !workbench.read(cx).can_create_for(&tab_root, ItemKind::Chat) {
            return;
        }
        let Some((group, tab)) = (if is_global {
            workbench.update(cx, |w, cx| {
                w.open_tab_for_project(tab_root.clone(), false, cx)
            })
        } else {
            workbench
                .update(cx, |w, cx| w.prepare_launch_slot(cx))
                .and_then(|(g, launcher)| {
                    let t = launcher
                        .or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(g, cx)))?;
                    Some((g, t))
                })
        }) else {
            return;
        };
        if let Ok(item) =
            self.hosted_chat_for(project_id, &tab_root, tab, Some(session_id), window, cx)
        {
            self.active_cloud_target = Some(project_id.to_owned());
            workbench.update(cx, |w, cx| w.place(group, Some(tab), item, cx));
        }
        cx.notify();
    }
    #[cfg(any(test, feature = "dev-capture"))]
    fn show(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.show_with_mode(root, false, cx);
    }

    fn show_with_mode(&mut self, root: PathBuf, isolated: bool, cx: &mut Context<Self>) {
        let is_global = !isolated
            && self
                .workbench
                .upgrade()
                .is_some_and(|w| w.read(cx).is_global_tabs());
        if !is_global && self.shown.root.as_ref() != Some(&root) {
            self.pages.clear();
            self.setup_slot = None;
        }
        if let Some(workbench) = self.workbench.upgrade() {
            let (active_root, roots) = workbench.update(cx, |w, cx| {
                if isolated {
                    w.show_isolated(root.clone(), cx);
                } else {
                    w.show(root.clone(), cx);
                }
                (w.root().cloned(), w.open_roots())
            });
            self.shown.root = active_root.or(Some(root));
            self.sync_local_roots(roots);
        } else {
            self.shown.root = Some(root);
        }
        if !is_global {
            self.close_all_pickers(cx);
        }
        self.sync_launcher_context(cx);
        self.sync_placeholders(cx);
        cx.notify();
    }

    // --------------------------------------------------- page state helpers

    fn page_mut(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) -> &mut LauncherPageState {
        self.pages.entry(slot).or_insert_with(|| {
            LauncherPageState::new(
                cx.focus_handle().tab_stop(false),
                cx.focus_handle().tab_stop(false),
            )
        })
    }

    fn remove_page(&mut self, slot: LauncherSlot) {
        self.pages.remove(&slot);
        if self.setup_slot == Some(slot) {
            self.setup_slot = None;
        }
    }

    fn is_picker_open(&self, slot: LauncherSlot) -> bool {
        self.pages.get(&slot).is_some_and(|p| p.picker_open)
    }

    fn set_picker_open(&mut self, slot: LauncherSlot, open: bool, cx: &mut Context<Self>) {
        let changed = self.pages.get(&slot).map(|p| p.picker_open) != Some(open)
            || (open
                && self
                    .pages
                    .iter()
                    .any(|(id, p)| *id != slot && p.picker_open));
        if open {
            for (id, state) in &mut self.pages {
                if *id != slot {
                    state.picker_open = false;
                }
                state.place_menu_open = false;
            }
            if let Some(pickers) = self.pages.get(&slot).and_then(|p| p.pickers.clone()) {
                pickers.update(cx, |p, cx| p.close(cx));
            }
            let tab_root = match slot {
                LauncherSlot::Tab(tab_id) => self
                    .workbench
                    .upgrade()
                    .and_then(|wb| wb.read(cx).tab_root(tab_id).cloned()),
                LauncherSlot::EmptyGroup(_) => self.shown.root.clone(),
            };
            if self.is_remote_slot(slot, tab_root.as_deref()) {
                self.retry_remote_inventory(slot, cx);
            } else if let Some(project_id) = self.slot_cloud_project(slot, tab_root.as_deref()) {
                crate::features::cloud::global_computer_agents(cx)
                    .update(cx, |s, cx| s.probe_status(&project_id, cx));
            } else {
                self.load_local_catalog(false, cx);
                self.check_active_models(ModelCheck::Menu, cx);
            }
        }
        let page = self.page_mut(slot, cx);
        page.picker_open = open;
        // A reopened menu shows the Agent in use again.
        if !open {
            page.install_preview = None;
        }
        if changed {
            cx.notify();
        }
    }

    /// The canonical runtime id of the active local Agent.
    pub(super) fn active_runtime_id(&self) -> Option<String> {
        if self.is_cloud_target() {
            return None;
        }
        self.active_installation()
            .map(|installation| agent_chat_runtime_id(&installation))
    }

    /// Whether the active local Agent's models are being read right now.
    pub(super) fn is_checking_active(&self, cx: &App) -> bool {
        self.active_runtime_id()
            .is_some_and(|id| self.book.read(cx).is_checking(&id))
    }

    /// Whether `runtime_id` last needed the person to sign in.
    pub(super) fn needs_sign_in(&self, runtime_id: &str, cx: &App) -> bool {
        self.book.read(cx).needs_sign_in(runtime_id)
    }

    /// Switches the active provider live while keeping the session menu open
    /// so its models and reasoning switch to the new provider at once.
    fn select_agent_live(&mut self, slot: LauncherSlot, id: String, cx: &mut Context<Self>) {
        if !self.is_slot_cloud(slot, None) {
            let store_loaded = self
                .preferences
                .as_ref()
                .is_none_or(|store| store.read(cx).loaded);
            let runtime_id = self.selection.select_explicit(&id, store_loaded);
            for page in self.pages.values_mut() {
                if matches!(page.target, DraftTarget::Local)
                    && page
                        .permission
                        .as_ref()
                        .is_some_and(|(owner, _)| owner.runtime != runtime_id)
                {
                    page.permission = None;
                }
            }
            if store_loaded && let Some(store) = self.preferences.clone() {
                store.update(cx, |store, cx| {
                    store.change(
                        |p| p.agent_routing = p.agent_routing.select_runtime(Some(&runtime_id)),
                        cx,
                    )
                });
            }
            self.routing = self.routing.select_runtime(Some(&runtime_id));
            self.chats.set_preferences(
                self.hidden_agents.clone(),
                self.routing.clone(),
                self.payments,
                cx,
            );
        }
        self.sync_placeholders(cx);
        self.check_active_models(ModelCheck::Menu, cx);
        cx.notify();
    }

    fn close_all_pickers(&mut self, cx: &mut Context<Self>) {
        let pickers: Vec<Entity<SessionPickers>> = self
            .pages
            .values()
            .filter_map(|p| p.pickers.clone())
            .collect();
        for state in self.pages.values_mut() {
            state.picker_open = false;
            state.place_menu_open = false;
        }
        for picker in pickers {
            picker.update(cx, |p, cx| p.close(cx));
        }
    }

    fn set_launch_error(&mut self, slot: LauncherSlot, error: String, cx: &mut Context<Self>) {
        self.page_mut(slot, cx).launch_error = Some(error);
    }

    fn clear_launch_error(&mut self, slot: LauncherSlot) {
        if let Some(state) = self.pages.get_mut(&slot) {
            state.launch_error = None;
        }
    }

    fn launch_error(&self, slot: LauncherSlot) -> Option<&str> {
        self.pages
            .get(&slot)
            .and_then(|p| p.launch_error.as_deref())
    }

    fn set_notice(
        &mut self,
        slot: LauncherSlot,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.page_mut(slot, cx).notice = Some(text.into());
        cx.notify();
    }

    fn clear_notice(&mut self, slot: LauncherSlot) {
        if let Some(state) = self.pages.get_mut(&slot) {
            state.notice = None;
        }
    }

    fn notice(&self, slot: LauncherSlot) -> Option<&str> {
        self.pages.get(&slot).and_then(|p| p.notice.as_deref())
    }

    fn has_attachments(&self, slot: LauncherSlot) -> bool {
        self.pages
            .get(&slot)
            .is_some_and(LauncherPageState::has_attachments)
    }

    fn on_input_changed(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) {
        self.sync_page_attachments(slot, cx);
        if let Some(page) = self.pages.get_mut(&slot)
            && let Some(input) = &page.input
        {
            // Read the document and caret from the same edit, including the
            // first keystroke before the input's cached value catches up.
            let field = input.read(cx);
            let (text, files) = crate::features::chat_session::prompt_document(field, cx);
            page.computer.edited(&text, &files);
            page.computer.query_at(&text, &files, field.caret(cx));
        }
        self.clear_notice(slot);
        cx.notify();
    }

    fn row_focus(
        &mut self,
        slot: LauncherSlot,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        self.page_mut(slot, cx)
            .row_focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    fn heading_focus(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) -> FocusHandle {
        self.page_mut(slot, cx).heading_focus.clone()
    }

    fn page_scroll(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) -> ScrollHandle {
        self.page_mut(slot, cx).scroll.clone()
    }

    #[cfg(test)]
    pub(crate) fn tab_input(&self, tab: Id) -> Option<Entity<TextInput>> {
        self.pages
            .get(&LauncherSlot::Tab(tab))
            .and_then(|p| p.input.clone())
    }

    #[cfg(test)]
    pub(super) fn has_tab_page(&self, tab: Id) -> bool {
        self.pages.contains_key(&LauncherSlot::Tab(tab))
    }

    #[cfg(test)]
    pub(super) fn staged_attachments(&self, tab: Id) -> Vec<(String, bool)> {
        self.pages
            .get(&LauncherSlot::Tab(tab))
            .map(|p| {
                p.attachments
                    .iter()
                    .map(|a| (a.display_name.clone(), a.is_image))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Synchronizes the dynamic placeholder on every mounted launcher page
    /// hero input strictly during state transitions — never during `render()`.
    pub(super) fn sync_placeholders(&self, cx: &mut Context<Self>) {
        let placeholder = launcher_placeholder(self.active_installation().as_ref());
        for state in self.pages.values() {
            if let Some(input) = &state.input {
                let text = match &state.target {
                    DraftTarget::Remote(draft) => draft.prompt.clone(),
                    _ => placeholder.clone(),
                };
                input.update(cx, |i, cx| i.set_placeholder(text, cx));
            }
        }
    }

    // --------------------------------------------------------- recent history

    fn sync_launcher_context(&mut self, cx: &mut Context<Self>) {
        self.prewarm_active_models(cx);
        self.ensure_recent_watch(cx);
    }

    /// Starts passively watching local conversation history for the shown
    /// project, ONLY if the user has already granted history discovery
    /// permission.
    fn ensure_recent_watch(&mut self, cx: &mut Context<Self>) {
        if !self.history_discovery(cx) {
            for (_, unwatch) in self.recent_watches.drain() {
                unwatch();
            }
            return;
        }
        let mut desired: HashSet<PathBuf> = HashSet::new();
        if !self.is_cloud_target()
            && let Some(root) = self.shown.root.as_ref()
            && root.is_dir()
        {
            desired.insert(root.clone());
        }
        let stale: Vec<PathBuf> = self
            .recent_watches
            .keys()
            .filter(|root| !desired.contains(*root))
            .cloned()
            .collect();
        for root in stale {
            if let Some(unwatch) = self.recent_watches.remove(&root) {
                unwatch();
            }
        }
        for root in desired {
            if self.recent_watches.contains_key(&root) {
                continue;
            }
            if let Some(unwatch) = self
                .chats
                .watch_recent_history(&root, self.wake.clone(), cx)
            {
                self.recent_watches.insert(root, unwatch);
            }
        }
    }

    /// Cached recent sessions for the current project (max 3), never starting
    /// discovery without explicit permission (Files view right sidebar).
    pub(super) fn recent_sessions(
        &self,
        cx: &App,
    ) -> Vec<crate::agent::contract::dto::SessionMetadata> {
        if let Some(project_id) = self.hosted_project() {
            return self.pool.cached_recent_sessions_for_project(
                &project_id,
                &self.shown.open_chats,
                3,
                cx,
            );
        }
        if !self.history_discovery(cx) {
            return Vec::new();
        }
        let Some(root) = self.shown.root.as_ref() else {
            return Vec::new();
        };
        self.chats
            .cached_recent_sessions(root, &self.shown.open_chats, 3)
    }

    /// Whether the launcher at `(group, tab)` has no typed draft, no staged
    /// attachments, and is not showing the History browser.
    pub(crate) fn is_untouched_blank_launcher(&self, group: Id, tab: Id, cx: &App) -> bool {
        if self.history.contains_key(&tab) {
            return false;
        }
        let slot = LauncherSlot::of(group, Some(tab));
        let Some(page) = self.pages.get(&slot) else {
            return true;
        };
        if page.has_attachments() {
            return false;
        }
        page.input
            .as_ref()
            .is_none_or(|input| input.read(cx).current_text(cx).trim().is_empty())
    }

    /// A just-seeded value can precede the editor's next change event.
    pub(in crate::app) fn can_seed_prompt(&self, group: Id, tab: Id, cx: &App) -> bool {
        self.is_untouched_blank_launcher(group, tab, cx)
            && self
                .pages
                .get(&LauncherSlot::Tab(tab))
                .and_then(|page| page.input.as_ref())
                .is_none_or(|input| {
                    input.read(cx).text().is_empty() && input.read(cx).current_text(cx).is_empty()
                })
    }

    /// Opens the cross-runtime chat history browser from Puppy Two's left sidebar.
    #[allow(dead_code)]
    pub(crate) fn open_history_from_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let Some((group, existing)) = workbench.update(cx, |wb, cx| wb.prepare_launch_slot(cx))
        else {
            return;
        };
        self.open_history(group, existing, window, cx);
    }

    /// Launches a local terminal tab from Puppy Two's left sidebar.
    #[allow(dead_code)]
    pub(crate) fn open_terminal_from_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_cloud_target() {
            return;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let Some((group, existing)) = workbench.update(cx, |wb, cx| wb.prepare_launch_slot(cx))
        else {
            return;
        };
        self.launch(group, existing, None, window, cx);
    }

    // --------------------------------------------------- selection & composer

    /// The currently selected Agent in the L1 composer: resolved cleanly from
    /// authoritative routing preferences + explicit choice + visible catalog.
    pub(super) fn active_installation(&self) -> Option<Installation> {
        let visible = self.visible_installations();
        self.selection.resolve_active(
            &visible,
            &self.hidden_agents,
            self.scanning,
            self.is_cloud_target(),
        )
    }

    /// Selects `id` as the active Agent for the L1 composer, persists the
    /// choice to `PreferencesStore.agent_routing`, updates all placeholders,
    /// and returns keyboard focus to `slot`'s prompt input.
    #[allow(dead_code)]
    fn select_agent(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_agent_live(slot, id, cx);
        self.set_picker_open(slot, false, cx);
        self.focus_page(slot, group, tab, window, cx);
        cx.notify();
    }

    // ------------------------------------------- provider parameter controls

    /// Preferences, the local Server, installation discovery and the first
    /// folder can arrive in any order. No polling or speculative cloud wake.
    fn prewarm_active_models(&mut self, cx: &mut Context<Self>) {
        if self.scanning || !self.chat_mode || self.is_cloud_target()
            || !self.preferences.as_ref().is_some_and(|store| store.read(cx).loaded)
            || !self.shown.root.as_ref().is_some_and(|root| self.shown.roots.contains(root))
        {
            return;
        }
        #[cfg(test)]
        if !self.discovery_override {
            return;
        }
        #[cfg(not(test))]
        if crate::features::computers::read_link(cx)
            .is_none_or(|connection| connection.status.is_none())
        {
            return;
        }
        self.load_local_catalog(false, cx);
        self.check_active_models(ModelCheck::Startup, cx);
    }

    fn check_active_models(&mut self, reason: ModelCheck, cx: &mut Context<Self>) {
        let startup = reason == ModelCheck::Startup;
        let force = reason == ModelCheck::Refresh;
        let Some(runtime_id) = self.active_runtime_id() else {
            return;
        };
        #[cfg(test)]
        if self.inspection_override.contains_key(&runtime_id) {
            return;
        }
        let (wanted, ready) = {
            let book = self.book.read(cx);
            if book.is_checking(&runtime_id) {
                return;
            }
            (
                book.wants_check(&runtime_id, crate::clock::now_ms()),
                book.access(&runtime_id) == Some(AgentAccess::Ready),
            )
        };
        if startup {
            if !self.shown.root.as_ref().is_some_and(|root| root.is_dir())
                || !self.book.update(cx, |book, _| book.claim_startup(&runtime_id))
            {
                return;
            }
        } else if !wanted && !force {
            return;
        }
        #[cfg(test)]
        self.model_checks.push(runtime_id.clone());
        // Tests that pin their discovery never start a real Agent.
        #[cfg(test)]
        if self.discovery_override {
            return;
        }
        let Some(root) = self.shown.root.clone().filter(|r| r.is_dir()) else {
            return;
        };
        // An Agent that was not ready is asked afresh, past the Server's cached
        // sign-in probe, so a sign-in finished in the meantime shows at once.
        let Ok(call) = self
            .chats
            .inspect_runtime(&root, &runtime_id, force || (!startup && !ready), cx)
        else {
            return;
        };
        self.book
            .update(cx, |book, cx| book.check(runtime_id, call, startup, cx));
    }

    /// Recheck only the local CLI chosen in onboarding, even before a project opens.
    pub(in crate::app) fn check_intro_runtime(&mut self, runtime: String, cx: &mut Context<Self>) {
        if self.book.read(cx).is_checking(&runtime) {
            return;
        }
        let root = crate::platform::paths::home_dir();
        match self.chats.inspect_runtime(&root, &runtime, true, cx) {
            Ok(call) => self.book.update(cx, |book, cx| book.check(runtime, call, false, cx)),
            Err(err) => self.book.update(cx, |book, cx| book.record(&runtime, Err(err), cx)),
        }
    }

    /// Whether the active Agent's own sign-in already opened in a terminal tab.
    pub(super) fn sign_in_opened(&self) -> bool {
        self.active_runtime_id()
            .is_some_and(|id| self.sign_in_opened.contains(&id))
    }

    /// The sign-in card's button. The active Agent's own sign-in opens in a
    /// new terminal tab of `group` (`cursor-agent login`), where the person
    /// signs in as they would anywhere; after that, or for an Agent without
    /// such a command, the button checks the Agent again.
    pub(super) fn sign_in_active(
        &mut self,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(installation) = self
            .active_installation()
            .filter(|_| !self.is_cloud_target())
        else {
            return;
        };
        let runtime_id = agent_chat_runtime_id(&installation);
        let command = crate::features::local_agents::sign_in_args(installation.id)
            .filter(|_| !self.sign_in_opened.contains(&runtime_id));
        if let (Some(args), Some(workbench)) = (command, self.workbench.upgrade()) {
            let root = {
                let w = workbench.read(cx);
                tab.and_then(|t| w.tab_root(t).cloned())
                    .or_else(|| w.root().cloned())
                    .filter(|root| w.can_create_for(root, ItemKind::Terminal))
            };
            if let Some(root) = root.filter(|r| r.is_dir()) {
                let item: Rc<dyn AgentBenchItem> = Rc::new(TerminalItem::launch_with(
                    root,
                    Some(installation),
                    args,
                    window,
                    cx,
                ));
                if workbench
                    .update(cx, |w, cx| w.place(group, None, item, cx))
                    .is_some()
                {
                    self.sign_in_opened.insert(runtime_id);
                    cx.notify();
                    return;
                }
            }
        }
        self.check_active_models(ModelCheck::Refresh, cx);
        cx.notify();
    }

    /// The person writes in the launcher of `tab`: the chat it would start is
    /// prepared in that tab's folder (see [`Self::keep_chat_ready`]). Showing
    /// the launcher alone never prepares a chat.
    fn prepare_chat_while_writing(
        &mut self,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let (root, can_chat) = {
            let w = workbench.read(cx);
            let root = tab
                .and_then(|t| w.tab_root(t).cloned())
                .or_else(|| w.root().cloned());
            let can_chat = root
                .as_ref()
                .is_some_and(|root| w.can_create_for(root, ItemKind::Chat));
            (root, can_chat)
        };
        if root
            .as_deref()
            .is_some_and(|r| !ConnectionTarget::from_tab_root(r).is_local())
        {
            return;
        }
        self.keep_chat_ready(root, can_chat, window, cx);
    }

    /// Keeps a chat prepared behind the first screen for the Agent it would
    /// start, in the folder it would start in: its Agent starts while the
    /// person writes, so sending only starts the turn.
    fn keep_chat_ready(
        &mut self,
        root: Option<PathBuf>,
        can_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_cloud_target() || !can_chat || !self.chat_mode {
            return;
        }
        let Some(root) = root
            .or_else(|| self.shown.root.clone())
            .filter(|r| r.is_dir())
        else {
            return;
        };
        let Some(installation) = self.active_installation().filter(|i| i.chat) else {
            return;
        };
        let runtime_id = agent_chat_runtime_id(&installation);
        // An Agent whose last check needed a sign-in (or failed) is not
        // prepared: preparing it would only fail, or ask for that sign-in
        // behind the person's back.
        if matches!(
            self.book.read(cx).access(&runtime_id),
            Some(AgentAccess::NeedsSignIn | AgentAccess::Unavailable)
        ) {
            return;
        }
        self.chats.reserve(&root, &runtime_id, window, cx);
    }

    /// Returns `(canonical_runtime_id, filtered_inspection)` for the active
    /// local Agent from what its last check found.
    fn active_inspection(&self, cx: &App) -> Option<(String, RuntimeInspection)> {
        let runtime_id = self.active_runtime_id()?;
        let book = self.book.read(cx);
        #[cfg(test)]
        let raw = self
            .inspection_override
            .get(&runtime_id)
            .or_else(|| book.models(&runtime_id))?;
        #[cfg(not(test))]
        let raw = book.models(&runtime_id)?;
        let selected_model = self
            .routing
            .routes
            .get(&runtime_id)
            .and_then(|r| r.model_id.as_deref());
        let filtered = filter_launcher_inspection(raw, self.payments, selected_model, cx);
        Some((runtime_id, filtered))
    }

    /// Effective `Model`, `Effort`, and `Mode` controls for the active local
    /// Agent, projected cleanly from its negotiated capabilities and saved
    /// per-runtime route preferences.
    fn active_controls(&self, cx: &App) -> Vec<AgentSessionControl> {
        let Some((runtime_id, inspection)) = self.active_inspection(cx) else {
            return Vec::new();
        };
        let route = self
            .routing
            .routes
            .get(&runtime_id)
            .cloned()
            .unwrap_or_default();
        resolve_runtime_controls(&inspection, &route)
    }

    /// Gets or creates `slot`'s `SessionPickers` entity (anchored downward for
    /// Act 1's upper-middle layout). Never mutates an existing picker entity
    /// during render.
    #[allow(dead_code)]
    fn ensure_page_pickers(
        &mut self,
        slot: LauncherSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SessionPickers> {
        if let Some(existing) = self.pages.get(&slot).and_then(|p| p.pickers.clone()) {
            return existing;
        }
        let pickers = cx.new(|cx| {
            let mut p = SessionPickers::new(window, cx);
            p.set_anchor_below(true);
            p
        });
        cx.subscribe(&pickers, move |s, _, event: &PickerEvent, cx| match event {
            PickerEvent::Select { id, value } => {
                s.select_control(slot, *id, value.clone(), cx);
            }
        })
        .detach();
        cx.observe(&pickers, move |s, pickers, cx| {
            if pickers.read(cx).is_open() && s.is_picker_open(slot) {
                s.set_picker_open(slot, false, cx);
            }
            cx.notify();
        })
        .detach();
        self.page_mut(slot, cx).pickers = Some(pickers.clone());
        pickers
    }

    /// Persists a model or effort choice for
    /// the active local Agent into `PreferencesStore.agent_routing` and syncs
    /// `AgentChats` immediately so the very next submitted turn uses it.
    fn select_control(
        &mut self,
        _slot: LauncherSlot,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some((runtime_id, inspection)) = self.active_inspection(cx) else {
            return;
        };
        let current = self
            .routing
            .routes
            .get(&runtime_id)
            .cloned()
            .unwrap_or_default();
        let patch = route_patch_for_control(&inspection, &current, id, &value);
        self.routing = self.routing.update_route(&runtime_id, &patch);
        let store_loaded = self
            .preferences
            .as_ref()
            .is_none_or(|store| store.read(cx).loaded);
        if store_loaded && let Some(store) = self.preferences.clone() {
            let runtime = runtime_id.clone();
            let patch = patch.clone();
            store.update(cx, |store, cx| {
                store.change(
                    |p| p.agent_routing = p.agent_routing.update_route(&runtime, &patch),
                    cx,
                )
            });
        }
        self.chats.set_preferences(
            self.hidden_agents.clone(),
            self.routing.clone(),
            self.payments,
            cx,
        );
        cx.notify();
    }

    /// Gets or creates `slot`'s L1 hero prompt input, initialized with the
    /// active Agent's placeholder. Never calls `cx.notify()` on existing child
    /// inputs during render.
    fn ensure_page_input(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let existing = self.pages.get(&slot).and_then(|p| p.input.clone());
        if let Some(input) = existing {
            return input;
        }
        let initial_placeholder = launcher_placeholder(self.active_installation().as_ref());
        let launcher = cx.weak_entity();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(initial_placeholder, true, 64_000, window, cx);
            crate::features::chat_session::session_menu::configure_prompt(&mut input, cx);
            input.token_renderer = Some(attachments::launcher_token_renderer(launcher, slot));
            input
        });
        cx.subscribe_in(
            &input,
            window,
            move |s, _, event: &InputEvent, w, cx| match event {
                InputEvent::Changed => {
                    s.on_input_changed(slot, cx);
                    s.prepare_chat_while_writing(tab, w, cx);
                }
                InputEvent::Submit => s.submit_hero(slot, group, tab, w, cx),
            },
        )
        .detach();
        cx.subscribe_in(&input, window, move |s, _, pasted: &PastedFiles, w, cx| {
            s.paste_files(slot, group, tab, pasted, w, cx);
        })
        .detach();
        self.page_mut(slot, cx).input = Some(input.clone());
        input
    }

    /// Focuses `slot`'s L1 hero prompt input immediately (creating the input
    /// eagerly if needed, so focus never waits for a render side effect).
    fn focus_page(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.ensure_page_input(slot, group, tab, window, cx);
        input.focus_handle(cx).focus(window, cx);
    }

    /// Submits `slot`'s L1 hero prompt (including any staged file/image
    /// attachments): creates a fresh chat tab on the selected Agent and hands
    /// off the draft + attachments without any extra click.
    fn submit_hero(
        &mut self,
        slot: LauncherSlot,
        fallback_group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.pages.get(&slot).and_then(|p| p.input.clone()) else {
            return;
        };
        // Submit can also arrive directly from the editor or a button.
        // Never turn an unconfirmed picker query into the first message.
        if self.pages.get(&slot).is_some_and(|p| p.computer.menu_open())
            || input.update(cx, |i, cx| i.composing(window, cx))
        {
            return;
        }
        self.sync_page_attachments(slot, cx);
        let tab_root = self.draft_root(slot, cx);
        let remote = self.is_remote_slot(slot, tab_root.as_deref());
        let target_cloud = self.slot_cloud_project(slot, tab_root.as_deref());
        let prompt = input.read(cx).current_text(cx);
        let has_attachments = if target_cloud.is_some() {
            self.has_cloud_attachments(slot)
        } else {
            self.has_attachments(slot)
        };
        if prompt.trim().is_empty() && !has_attachments {
            return;
        }
        if remote {
            self.submit_remote_draft(slot, window, cx);
            return;
        }
        let cloud_attachments = if target_cloud.is_some() {
            self.build_cloud_attachments(slot)
        } else {
            Vec::new()
        };
        let computer_choice = target_cloud.as_deref().and_then(|project_id| {
            let store = crate::features::cloud::global_computer_agents(cx);
            store.read(cx).active_selection(project_id)
        });
        if let (Some(cloud_project), Some(choice)) =
            (target_cloud.as_deref(), computer_choice.as_ref())
        {
            use crate::features::cloud::agent_compute::Readiness;
            let store = crate::features::cloud::global_computer_agents(cx);
            let readiness = store.read(cx).readiness(cloud_project, &choice.agent);
            if let Readiness::Failed(reason) = &readiness {
                self.set_launch_error(slot, reason.clone(), cx);
                self.set_picker_open(slot, true, cx);
                return;
            }
            if matches!(readiness, Readiness::NeedsSignIn | Readiness::SigningIn) {
                // Keep the text; send it once the CLI is signed in there. The
                // send itself opens the sign-in, unless one is open already.
                self.pending_computer_send = Some(PendingComputerSend {
                    slot,
                    group: fallback_group,
                    tab,
                    project_id: cloud_project.to_owned(),
                    agent: choice.agent.clone(),
                });
                if readiness == Readiness::NeedsSignIn {
                    let agent = choice.agent.clone();
                    store.update(cx, |s, cx| s.request_sign_in(cloud_project, &agent, cx));
                }
                self.set_picker_open(slot, false, cx);
                self.clear_notice(slot);
                cx.notify();
                return;
            }
        }
        if let Some(cloud_project) = target_cloud.as_deref() {
            let chat_plane_ready = self.ensure_cloud_chat_plane(cloud_project, cx);
            if !chat_plane_ready {
                let shared = self.effective_hosted_shared(cloud_project, cx);
                self.set_picker_open(slot, false, cx);
                self.pending_cloud_prompt = Some(PendingCloudPrompt {
                    slot,
                    tab,
                    project_id: cloud_project.to_owned(),
                    prompt,
                    attachments: cloud_attachments,
                    shared,
                });
                self.set_notice(
                    slot,
                    crate::localization::t("cloud.loading.startingWorkspace"),
                    cx,
                );
                return;
            }
        }
        let local_choice = if target_cloud.is_none() {
            let Some(installation) = self.active_installation() else {
                self.set_picker_open(slot, true, cx);
                return;
            };
            if self.local_choice_missing(&installation) {
                self.set_launch_error(
                    slot,
                    crate::localization::t("hosts.agent.chooseAgain").into(),
                    cx,
                );
                self.set_picker_open(slot, true, cx);
                return;
            }
            Some(installation)
        } else {
            None
        };
        let group = tab
            .and_then(|id| {
                self.workbench
                    .upgrade()
                    .and_then(|wb| wb.read(cx).group_of(id))
            })
            .unwrap_or(fallback_group);
        let mut computer = self.page_mut(slot, cx).computer.clone();
        computer.close_menu();
        if target_cloud.is_none() && computer.needs_document(&prompt) {
            let (text, files) = crate::features::chat_session::prompt_document(input.read(cx), cx);
            if let Err(reason) = computer.resolve(&text, &files, cx) {
                self.set_notice(slot, reason, cx);
                return;
            }
        }
        let runtime = local_choice
            .as_ref()
            .map(agent_chat_runtime_id)
            .or_else(|| computer_choice.as_ref().map(|c| c.agent.clone()));
        let Ok(mode) = runtime.as_deref().map_or(Ok(None), |id| {
            self.draft_permission(slot, id, target_cloud.as_deref(), cx)
        }) else {
            self.reject_draft_permission(slot, cx);
            return;
        };
        let submission = LauncherSubmission {
            prompt: self.build_seeded_submission(slot, cx),
            mode,
            computer,
        };
        self.set_picker_open(slot, false, cx);
        self.clear_notice(slot);
        if let Some(page) = self.pages.get_mut(&slot) {
            page.attachments.clear();
            page.permission = None;
            page.computer = Default::default();
        }
        input.update(cx, |i, cx| i.set_text("", cx));
        if let Some(cloud_project) = target_cloud {
            let shared = self.effective_hosted_shared(&cloud_project, cx);
            if let Some(choice) = computer_choice {
                self.launch_computer_chat_with_prompt(
                    &cloud_project,
                    group,
                    tab,
                    choice,
                    submission.mode,
                    prompt,
                    window,
                    cx,
                );
            } else {
                let needs_compute_wake = !self.pool.is_live(&cloud_project);
                self.launch_hosted_with_prompt(
                    &cloud_project,
                    group,
                    tab,
                    prompt,
                    cloud_attachments,
                    shared,
                    window,
                    cx,
                );
                if needs_compute_wake {
                    cx.emit(LauncherEvent::WakeCloudCompute {
                        project_id: cloud_project,
                        submit: true,
                    });
                }
            }
        } else if let Some(installation) = local_choice {
            let runtime_id = agent_chat_runtime_id(&installation);
            let store_loaded = self
                .preferences
                .as_ref()
                .is_none_or(|store| store.read(cx).loaded);
            self.selection.select_explicit(&runtime_id, store_loaded);
            if store_loaded && let Some(store) = self.preferences.clone() {
                let runtime = runtime_id.clone();
                store.update(cx, |store, cx| {
                    store.change(
                        |p| p.agent_routing = p.agent_routing.select_runtime(Some(&runtime)),
                        cx,
                    )
                });
            }
            self.launch_seeded_submission(group, tab, &runtime_id, submission, window, cx);
        }
    }

    /// Creates a hosted Cloud Agent chat tab on `project_id` with an initial
    /// prompt and/or multimodal image attachments already submitted.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn launch_hosted_with_prompt(
        &mut self,
        project_id: &str,
        group: Id,
        tab: Option<Id>,
        prompt: String,
        attachments: Vec<po_client::cloud_access::chat_metadata::CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(workbench) = self.workbench.upgrade() else {
            return false;
        };
        let is_global = workbench.read(cx).is_global_tabs();
        let tab_root = if is_global {
            ConnectionTarget::cloud_tab_root(project_id)
        } else {
            let Some(root) = self.pool.isolated_root_for(project_id)
                .or_else(|| workbench.read(cx).root().cloned())
            else {
                return false;
            };
            root
        };
        {
            let w = workbench.read(cx);
            if !w.can_create_for(&tab_root, ItemKind::Chat)
                || (!is_global && tab.is_some_and(|id| !w.launcher_available(&tab_root, id)))
            {
                return false;
            }
        }
        let slot = LauncherSlot::of(group, tab);
        self.clear_launch_error(slot);
        let Some(id) = tab.or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(group, cx)))
        else {
            return false;
        };
        if is_global {
            workbench.update(cx, |w, cx| {
                w.set_tab_root(id, tab_root.clone(), cx);
            });
        }
        match self.pool.built_in_chat_for_project(
            project_id,
            &tab_root,
            None,
            Some(prompt),
            attachments,
            shared,
            window,
            cx,
        ) {
            Ok(item) => {
                self.hosted_locked = false;
                self.remove_page(slot);
                self.remove_page(LauncherSlot::Tab(id));
                self.active_cloud_target = Some(project_id.to_owned());
                workbench.update(cx, |w, cx| w.place(group, Some(id), Rc::new(item), cx));
            }
            Err(error) => {
                self.set_launch_error(LauncherSlot::Tab(id), error, cx);
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    /// Opens a new chat of `choice` (one of the cloud computer's CLIs) on
    /// `project_id`'s computer and sends `prompt` there, through its Server
    /// (without a hosted Cloud Agent run or waking the hosted sandbox).
    #[allow(clippy::too_many_arguments)]
    fn launch_computer_chat_with_prompt(
        &mut self,
        project_id: &str,
        group: Id,
        tab: Option<Id>,
        choice: crate::features::cloud::agent_compute::AgentChoice,
        mode: Option<String>,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let is_global = workbench.read(cx).is_global_tabs();
        let tab_root = if is_global {
            ConnectionTarget::cloud_tab_root(project_id)
        } else {
            let Some(root) = self
                .pool
                .isolated_root_for(project_id)
                .or_else(|| workbench.read(cx).root().cloned())
            else {
                return;
            };
            root
        };
        let can_chat = {
            let w = workbench.read(cx);
            if let Some(tab) = tab
                && !is_global
                && !w.launcher_available(&tab_root, tab)
            {
                return;
            }
            w.can_create_for(&tab_root, ItemKind::Chat)
        };
        if !can_chat {
            return;
        }
        let slot = LauncherSlot::of(group, tab);
        self.clear_launch_error(slot);
        let Some(id) = tab.or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(group, cx)))
        else {
            return;
        };
        if is_global {
            workbench.update(cx, |w, cx| {
                w.set_tab_root(id, tab_root.clone(), cx);
            });
        }
        match self.pool.computer_chat_for_project(
            project_id,
            &tab_root,
            None,
            &choice.agent,
            choice.model,
            mode,
            Some(prompt),
            window,
            cx,
        ) {
            Ok(item) => {
                self.hosted_locked = false;
                self.remove_page(slot);
                self.remove_page(LauncherSlot::Tab(id));
                self.active_cloud_target = Some(project_id.to_owned());
                workbench.update(cx, |w, cx| w.place(group, Some(id), Rc::new(item), cx));
            }
            Err(error) => {
                self.set_launch_error(LauncherSlot::Tab(id), error, cx);
            }
        }
        cx.notify();
    }

    /// Resolves whether `project_id` lives on a shared Team Cloud Computer
    /// (`OrganizationMembership::is_default == false`) rather than the user's Personal
    /// Cloud Computer (`is_default == true`).
    pub(crate) fn is_team_cloud_project(&self, project_id: &str, cx: &App) -> bool {
        let org_id = self
            .cloud_catalog
            .as_ref()
            .and_then(|catalog| {
                catalog
                    .read(cx)
                    .projects()
                    .iter()
                    .find(|e| e.id == project_id)
                    .and_then(|e| e.org.as_deref())
                    .map(str::to_owned)
            })
            .or_else(|| crate::features::cloud::owner_of(project_id, cx));
        if let Some(org) = org_id.as_deref()
            && let Some(machines) = crate::features::cloud::global_machines_read(cx)
            && let Some(machine) = machines.organizations().iter().find(|m| m.id == org)
        {
            return !machine.is_default;
        }
        self.pool.is_team_machine(project_id)
    }

    /// Re-syncs every warm Cloud Machine's `team_machine` flag once `CloudCatalog`
    /// or `CloudOrganizations` hydrates.
    fn sync_cloud_hub_kinds(&mut self, cx: &App) {
        for project_id in self.pool.warm_projects() {
            let org_id = self
                .cloud_catalog
                .as_ref()
                .and_then(|catalog| {
                    catalog
                        .read(cx)
                        .projects()
                        .iter()
                        .find(|e| e.id == project_id)
                        .and_then(|e| e.org.as_deref())
                        .map(str::to_owned)
                })
                .or_else(|| crate::features::cloud::owner_of(&project_id, cx));
            if let Some(org) = org_id.as_deref()
                && let Some(machines) = crate::features::cloud::global_machines_read(cx)
                && let Some(machine) = machines.organizations().iter().find(|m| m.id == org)
            {
                self.pool.set_team_machine(&project_id, !machine.is_default);
            }
        }
    }

    /// Effective initial visibility for a new task on `project_id`.
    /// Decision D: cloud computer chats belong only to the device owner.
    pub(super) fn effective_hosted_shared(&self, _project_id: &str, _cx: &App) -> bool {
        false
    }

    /// Prefills and focuses a blank launcher slot's composer input (used when
    /// clicking "New task from this" on a teammate's task).
    pub(in crate::app) fn seed_draft_prompt(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hosted_locked = false;
        let input = self.ensure_page_input(slot, group, tab, window, cx);
        input.update(cx, |i, cx| i.set_text(text, cx));
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Opens a fresh blank launcher tab in IDE isolated mode seeded from a
    /// teammate's Cloud task.
    pub(in crate::app) fn fork_cloud_task_isolated(
        &mut self,
        seed: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let Some((group, existing)) = workbench.update(cx, |w, cx| w.prepare_launch_slot(cx))
        else {
            return;
        };
        let tab = existing.or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(group, cx)));
        let slot = LauncherSlot::of(group, tab);
        self.seed_draft_prompt(slot, group, tab, seed, window, cx);
    }

    /// Signed-in Cloud user id recorded for `project_id`.
    pub(crate) fn current_cloud_user(&self, project_id: &str) -> Option<String> {
        self.pool.current_user(project_id).map(str::to_owned)
    }

    /// Whether `project_id` has a live attached `workbench_id` in `MachinePool`.
    #[cfg(test)]
    pub(crate) fn has_cloud_workbench(&self, project_id: &str) -> bool {
        self.pool.has_workbench(project_id)
    }
    /// The hosted Cloud Machine currently targeted by the active tab/slot
    /// (available as soon as its Chat Control Plane Hub is attached).
    pub fn hosted_project(&self) -> Option<String> {
        self.effective_cloud_project()
            .filter(|id| self.pool.has_chat_plane(id))
    }
    /// Whether the active tab/slot targets a live Cloud Machine.
    #[cfg(test)]
    pub(crate) fn is_hosted(&self) -> bool {
        self.hosted_project().is_some()
    }
    /// Cloud Machine id currently targeted by the active tab/slot (whether
    /// still connecting silently or already live in `MachinePool`).
    pub(crate) fn effective_cloud_project(&self) -> Option<String> {
        self.active_cloud_target
            .clone()
            .or_else(|| self.pool.isolated_project())
    }
    /// Whether the active tab/slot targets a Cloud Machine (connecting or live).
    pub(crate) fn is_cloud_target(&self) -> bool {
        self.effective_cloud_project().is_some()
    }
    /// Whether `project_id`'s Chat Control Plane (`Hub`) is mounted.
    pub(crate) fn has_cloud_chat_plane(&self, project_id: &str) -> bool {
        self.pool.has_chat_plane(project_id)
    }
    /// Whether `project_id`'s Compute / Sandbox Plane is currently `Live`.
    pub(crate) fn is_cloud_live(&self, project_id: &str) -> bool {
        self.pool.is_live(project_id)
    }
    /// Explicit per-machine connection FSM state for `project_id`.
    pub(crate) fn cloud_state(&self, project_id: &str) -> machine_pool::ConnectionState {
        self.pool.state(project_id)
    }
    /// Updates the live server boot stage for `project_id`, notifying observers
    /// only when the stage actually advances.
    pub(crate) fn update_cloud_boot_stage(
        &mut self,
        project_id: &str,
        stage: po_client::cloud_access::opening::BootStage,
        cx: &mut Context<Self>,
    ) {
        if self.pool.set_boot_stage(project_id, stage) {
            cx.notify();
        }
    }
    /// Latest server boot stage reported while `project_id` is opening.
    pub(crate) fn cloud_boot_stage(
        &self,
        project_id: &str,
    ) -> Option<po_client::cloud_access::opening::BootStage> {
        self.pool.boot_stage(project_id)
    }
    /// The chats each cloud computer's Server keeps, as of the last time it
    /// answered.
    pub(crate) fn all_cloud_computer_chats(
        &self,
        cx: &App,
    ) -> Vec<(
        String,
        Vec<crate::agent::contract::session_port::SessionSummary>,
    )> {
        let Some(store) =
            cx.try_global::<crate::features::cloud::agent_compute::store::GlobalComputerAgents>()
        else {
            return Vec::new();
        };
        let store = store.0.read(cx);
        self.pool
            .warm_projects()
            .into_iter()
            .filter_map(|project_id| {
                let chats = store.project(&project_id)?.chats.clone();
                (!chats.is_empty()).then_some((project_id, chats))
            })
            .collect()
    }
    /// Opens a fresh empty hosted Team Channel tab on `project_id` in the workbench.
    pub(crate) fn new_hosted_team_chat(
        &mut self,
        project_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project_id) = project_id
            .map(str::to_owned)
            .or_else(|| self.hosted_project())
        else {
            return;
        };
        if !self.ensure_cloud_chat_plane(&project_id, cx) {
            return;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let is_global = workbench.read(cx).is_global_tabs();
        let tab_root = if is_global {
            ConnectionTarget::cloud_tab_root(&project_id)
        } else {
            let Some(root) = self
                .pool
                .isolated_root_for(&project_id)
                .or_else(|| workbench.read(cx).root().cloned())
            else {
                return;
            };
            root
        };
        if !workbench.read(cx).can_create_for(&tab_root, ItemKind::Chat) {
            return;
        }
        let Some((group, tab)) = (if is_global {
            workbench.update(cx, |w, cx| {
                w.open_tab_for_project(tab_root.clone(), false, cx)
            })
        } else {
            workbench
                .update(cx, |w, cx| w.prepare_launch_slot(cx))
                .and_then(|(g, launcher)| {
                    let t = launcher
                        .or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(g, cx)))?;
                    Some((g, t))
                })
        }) else {
            return;
        };
        let default_shared = self.is_team_cloud_project(&project_id, cx);
        if let Ok(item) = self.pool.built_in_chat_for_project(
            &project_id,
            &tab_root,
            None,
            None,
            Vec::new(),
            default_shared,
            window,
            cx,
        ) {
            self.active_cloud_target = Some(project_id);
            workbench.update(cx, |w, cx| w.place(group, Some(tab), Rc::new(item), cx));
        }
        cx.notify();
    }

    /// Installations offered by launchers: detected agents the user has not
    /// hidden, then the bundled Built-in Agent (never hidden); in Cloud, the
    /// hosted Agent only.
    pub(crate) fn visible_installations(&self) -> Vec<Installation> {
        if self.is_cloud_target() {
            return vec![hosted_installation()];
        }
        self.local_installations()
            .iter()
            .filter(|i| i.bundled() || !self.hidden_agents.iter().any(|h| h == i.id))
            .cloned()
            .collect()
    }

    /// Launches a fresh preferred/detected local Agent chat tab in `(group, tab)`.
    pub(crate) fn launch_preferred_chat(
        &mut self,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::agent::contract::runtime::Runtime;
        let installation = self.active_installation().unwrap_or_else(|| Installation {
            runtime: Runtime::PUPPYONE,
            id: agents::BUILT_IN_AGENT_ID,
            label: agents::BUILT_IN_AGENT_LABEL.into(),
            executable: PathBuf::new(),
            chat: true,
        });
        self.chat_mode = true;
        self.launch(group, tab, Some(installation), window, cx);
    }

    /// Launches a fresh local Agent chat tab on `runtime_id` in `(group, tab)`.
    pub(crate) fn launch_runtime_chat(
        &mut self,
        group: Id,
        tab: Option<Id>,
        runtime_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_cloud_target() {
            return;
        }
        let Some(installation) = self
            .visible_installations()
            .into_iter()
            .find(|i| agent_chat_runtime_id(i) == runtime_id)
        else {
            return;
        };
        self.chat_mode = true;
        self.launch(group, tab, Some(installation), window, cx);
    }

    /// Launches a fresh local Agent chat tab on `runtime_id` with `initial_prompt`
    /// seeded and armed for one-shot auto-submit once the controller initializes.
    pub(crate) fn launch_seeded_runtime_chat(
        &mut self,
        group: Id,
        tab: Option<Id>,
        runtime_id: &str,
        initial_prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_seeded_submission(
            group,
            tab,
            runtime_id,
            LauncherSubmission::plain(initial_prompt),
            window,
            cx,
        );
    }

    /// Launches a fresh local Agent chat tab on `runtime_id` with a full
    /// [`LauncherSubmission`] (text segments + staged file/image attachments).
    fn launch_seeded_submission(
        &mut self,
        group: Id,
        tab: Option<Id>,
        runtime_id: &str,
        submission: LauncherSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pool.is_isolated_hosted() {
            return;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let (root, roots, can_chat) = {
            let w = workbench.read(cx);
            let Some(root) = tab
                .and_then(|t| w.tab_root(t).cloned())
                .or_else(|| w.root().cloned())
            else {
                return;
            };
            if !ConnectionTarget::from_tab_root(&root).is_local() {
                return;
            }
            if let Some(tab) = tab
                && !w.launcher_available(&root, tab)
            {
                return;
            }
            (
                root.clone(),
                w.open_roots(),
                w.can_create_for(&root, ItemKind::Chat),
            )
        };
        if !can_chat {
            return;
        }
        self.sync_local_roots(roots);
        let slot = LauncherSlot::of(group, tab);
        self.chat_mode = true;
        self.clear_launch_error(slot);
        match self
            .chats
            .prepare_seeded_submission(&root, runtime_id, submission, window, cx)
        {
            Ok(item) => {
                self.remove_page(slot);
                workbench.update(cx, |w, cx| w.place(group, tab, Rc::new(item), cx));
            }
            Err(error) => {
                self.set_launch_error(slot, error, cx);
            }
        }
        cx.notify();
    }

    /// `discovery.refresh`: rescan local agent installations; every Agent's
    /// models are read again when next asked, the active one at once.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.discovery.update(cx, |s, cx| s.refresh(cx));
        self.sync_inventory(cx);
        self.book.update(cx, |book, cx| book.mark_stale(cx));
        self.check_active_models(ModelCheck::Refresh, cx);
    }

    /// Opens a built-in PuppyOne Agent chat on `project_id`'s cloud computer
    /// through its PuppyOne Server.
    fn hosted_chat_for(
        &mut self,
        project_id: &str,
        root: &std::path::Path,
        _tab: Id,
        restore_session_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Rc<dyn AgentBenchItem>, String> {
        let default_shared = if restore_session_id.is_some() {
            false
        } else {
            self.effective_hosted_shared(project_id, cx)
        };
        let item = self.pool.built_in_chat_for_project(
            project_id,
            root,
            restore_session_id,
            None,
            Vec::new(),
            default_shared,
            window,
            cx,
        )?;
        Ok(Rc::new(item))
    }

    /// `prepareAgentChatWorkbenchItem(project, itemId, runtimeId)` or, with
    /// a session, `restoreAgentChatWorkbenchItem`.
    fn chat(
        &mut self,
        root: &std::path::Path,
        runtime_id: &str,
        session_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Rc<dyn AgentBenchItem>, String> {
        let item = self
            .chats
            .prepare(root, runtime_id, session_id, window, cx)?;
        Ok(Rc::new(item))
    }

    /// A launcher row: a chat on `installation` (in chat mode), its CLI in a
    /// terminal, or the shell.
    fn launch(
        &mut self,
        group: Id,
        tab: Option<Id>,
        installation: Option<Installation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let (root, roots, can_chat, can_terminal) = {
            let w = workbench.read(cx);
            let Some(root) = tab
                .and_then(|t| w.tab_root(t).cloned())
                .or_else(|| w.root().cloned())
            else {
                return;
            };
            // Preparation belongs to the exact launcher; a stale click
            // cannot replace an existing session.
            if let Some(tab) = tab
                && !w.launcher_available(&root, tab)
            {
                return;
            }
            (
                root.clone(),
                w.open_roots(),
                w.can_create_for(&root, ItemKind::Chat),
                w.can_create_for(&root, ItemKind::Terminal),
            )
        };
        self.sync_local_roots(roots);
        let slot = LauncherSlot::of(group, tab);
        if self.is_remote_slot(slot, Some(&root)) {
            return;
        }
        // Cloud: the hosted Agent only, no session lease of this machine.
        if let Some(project_id) = self.slot_cloud_project(slot, Some(&root)) {
            if !installation.as_ref().is_some_and(|i| i.chat) || !can_chat {
                return;
            }
            self.clear_launch_error(slot);
            let Some(id) =
                tab.or_else(|| workbench.update(cx, |w, cx| w.new_launcher_tab(group, cx)))
            else {
                return;
            };
            match self.hosted_chat_for(&project_id, &root, id, None, window, cx) {
                Ok(item) => {
                    self.remove_page(slot);
                    self.remove_page(LauncherSlot::Tab(id));
                    self.active_cloud_target = Some(project_id);
                    workbench.update(cx, |w, cx| w.place(group, Some(id), item, cx));
                }
                Err(error) => {
                    self.set_launch_error(LauncherSlot::Tab(id), error, cx);
                }
            }
            cx.notify();
            return;
        }
        let chat = installation
            .as_ref()
            .is_some_and(|i| i.chat && self.chat_mode);
        if !(if chat { can_chat } else { can_terminal }) {
            return;
        }
        self.clear_launch_error(slot);
        let item = if let Some(installation) = installation.clone().filter(|_| chat) {
            // `prepareAgentChatWorkbenchItem(project, itemId, recipe.id)`;
            // `launchError`: a refused creation stays on the launcher with
            // its reason.
            match self.chat(
                &root,
                &agent_chat_runtime_id(&installation),
                None,
                window,
                cx,
            ) {
                Ok(item) => item,
                Err(error) => {
                    self.set_launch_error(slot, error, cx);
                    cx.notify();
                    return;
                }
            }
        } else {
            Rc::new(TerminalItem::launch(root, installation, window, cx))
        };
        self.remove_page(slot);
        workbench.update(cx, |w, cx| w.place(group, tab, item, cx));
        cx.notify();
    }

    /// Revalidate both identities and today's grant before opening history or a chat.
    pub(super) fn remote_computer(
        device_id: &str,
        folder_id: &str,
        cx: &App,
    ) -> Result<(Arc<po_client::server_access::connections::ServerConnections>, String, String), String> {
        let denied = || crate::localization::t("hosts.folder.denied").to_string();
        let catalog = crate::features::computers::current(cx).ok_or_else(denied)?;
        let (device, folder) = catalog
            .remote_agent_for(device_id, Some(folder_id))
            .ok_or_else(denied)?;
        let servers = catalog.servers().ok_or_else(denied)?;
        servers
            .bind_folder(device_id, folder_id)
            .map_err(|_| denied())?;
        let name = catalog.device_label(device);
        let prompt = if folder.is_home {
            crate::localization::tf("hosts.paths.askMachine", &[("machine", name.clone().into())])
        } else {
            crate::localization::tf("hosts.paths.askIn", &[("folder", device.path_label(folder).into())])
        };
        Ok((servers, name, prompt))
    }

    /// The History of the other computer's folder `folder_id`.
    pub(super) fn remote_computer_history(
        &self,
        device_id: &str,
        folder_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<HistoryBrowser>, String> {
        let (servers, device_name, _) = Self::remote_computer(device_id, folder_id, cx)?;
        Ok(self
            .pool
            .remote_computer_history(servers, folder_id, &device_name, window, cx))
    }

    pub(super) fn remote_computer_chat_for(
        &mut self,
        device_id: &str,
        folder_id: &str,
        tab_root: &std::path::Path,
        saved: (&str, Option<&str>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Rc<dyn AgentBenchItem>, String> {
        let (servers, device_name, prompt) = Self::remote_computer(device_id, folder_id, cx)?;
        let (sid, expected) = saved;
        let port = crate::features::session_ports::LazyRemoteAgentSessionPort::new(
            servers,
            folder_id.to_owned(),
            device_name,
        );
        // Status-feed placeholders have no provider until GetRuns answers.
        let expected = expected.filter(|id| !id.is_empty() && *id != "remote-host");
        port.restore_saved_session(sid.to_owned(), expected.map(str::to_owned))
            .map_err(|e| e.message)?;
        let start = machine_pool::RemoteChat::Restore {
            port,
            session: sid.to_owned(),
        };
        let item = self
            .pool
            .remote_computer_chat(start, prompt, tab_root, window, cx);
        Ok(Rc::new(item))
    }

    /// Restore a saved chat on its bound machine, or reopen a shell.
    fn reopen(
        &mut self,
        root: &std::path::Path,
        _tab: Id,
        item: &RetainedItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Rc<dyn AgentBenchItem>, String> {
        if let Some((device_id, folder_id)) = ConnectionTarget::remote_target_from_tab_root(root) {
            let (device_id, folder_id) = (device_id.to_owned(), folder_id.to_owned());
            if let RetainedItem::Chat {
                thread, runtime_id, ..
            } = item
            {
                let sid = thread.as_deref().ok_or_else(|| {
                    crate::localization::t("agent.history.openError.sessionNotFound").to_string()
                })?;
                return self.remote_computer_chat_for(
                    &device_id,
                    &folder_id,
                    root,
                    (sid, runtime_id.as_deref()),
                    window,
                    cx,
                );
            }
        }
        let cloud_project = ConnectionTarget::cloud_project_from_tab_root(root)
            .map(str::to_owned)
            .or_else(|| self.pool.isolated_project());
        match item {
            RetainedItem::Chat {
                runtime,
                thread,
                runtime_id,
                ..
            } if cloud_project.is_some() => {
                if item.is_removed_provider() {
                    return Err(crate::localization::t("native.agent.removed").to_string());
                }
                let project_id = cloud_project.unwrap();
                if let Some((agent, thread)) =
                    crate::features::cloud::agent_compute::retained_computer_chat(
                        runtime_id.as_deref(),
                        runtime.as_str(),
                        thread.as_deref(),
                    )
                {
                    let item = self.pool.computer_chat_for_project(
                        &project_id,
                        root,
                        thread.as_deref(),
                        &agent,
                        None,
                        None,
                        None,
                        window,
                        cx,
                    )?;
                    return Ok(Rc::new(item));
                }
                Err(crate::localization::t("native.agent.removed").to_string())
            }
            RetainedItem::Chat {
                runtime,
                thread,
                runtime_id,
                ..
            } => {
                if item.is_removed_provider() {
                    return Err(crate::localization::t("native.agent.removed").to_string());
                }
                // Even a legacy thread must be verified by the Server. Never
                // erase a saved ID to make it look like a new draft.
                let thread = thread.clone();
                if thread.is_some() && runtime_id.is_none() && runtime.is_empty() {
                    return self.chat(root, "", thread, window, cx);
                }
                let runtime_id = runtime_id.clone().or_else(|| {
                    self.installations
                        .iter()
                        .find(|i| i.runtime.to_provider_id() == *runtime)
                        .map(agent_chat_runtime_id)
                });
                let runtime_id = runtime_id.ok_or_else(|| {
                    crate::localization::t("native.agent.uninstalled").to_string()
                })?;
                self.chat(root, &runtime_id, thread, window, cx)
            }
            RetainedItem::Terminal { .. } => Ok(Rc::new(TerminalItem::launch(
                root.to_path_buf(),
                None,
                window,
                cx,
            ))),
            RetainedItem::Panel { package, panel, instance } => {
                Ok(self.panel_item(root, package, panel, instance, cx))
            }
            RetainedItem::Launcher => Err("A launcher has no item.".into()),
        }
    }
}

/// The right sidebar's workbench over its launcher: the launcher is the
/// workbench's host, and the workbench redraws when the launcher changes.
pub(crate) fn compose(
    window: &mut Window,
    cx: &mut App,
) -> (Entity<AgentBench>, Entity<AgentBenchLauncher>) {
    let workbench = cx.new(|cx| AgentBench::new(window, cx));
    let launcher = cx.new(|cx| AgentBenchLauncher::new(workbench.downgrade(), window, cx));
    workbench.update(cx, |w, cx| {
        w.set_host(Rc::new(launcher.clone()));
        cx.observe(&launcher, |_, _, cx| cx.notify()).detach();
    });
    (workbench, launcher)
}

impl AgentBenchHost for Entity<AgentBenchLauncher> {
    fn pane_location(
        &self,
        tab: Id,
        cx: &App,
    ) -> Option<crate::features::agent_bench::PaneLocation> {
        self.read(cx).location_for_tab(tab, cx)
    }

    fn composing(&self, window: &mut Window, cx: &mut App) -> bool {
        let focused = self.read(cx).pages.values()
            .filter_map(|page| page.input.as_ref())
            .find(|input| input.focus_handle(cx).contains_focused(window, cx))
            .cloned();
        focused.is_some_and(|input| input.update(cx, |s, cx| s.composing(window, cx)))
    }

    fn launcher(&self, context: LauncherContext, window: &mut Window, cx: &mut App) -> AnyElement {
        self.update(cx, |l, cx| l.render_launcher(context, window, cx))
    }
    fn focus_launcher(&self, group: Id, tab: Option<Id>, window: &mut Window, cx: &mut App) {
        let slot = LauncherSlot::of(group, tab);
        self.update(cx, |l, cx| l.focus_page(slot, group, tab, window, cx));
    }
    fn chat_title(&self, tab: Id, cx: &App) -> Option<String> {
        let sessions = self.read(cx).sessions.as_ref()?.upgrade()?;
        sessions.read(cx).chat_title_for_tab(tab).map(str::to_owned)
    }
    fn launcher_title(&self, tab: Id, cx: &App) -> Option<String> {
        self.read(cx)
            .history
            .contains_key(&tab)
            .then(|| crate::localization::t("agent.history.title").into())
    }
    fn pending_view(
        &self,
        pending: &PendingCard,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.read(cx).render_pending_card(self.clone(), pending, cx)
    }
    fn draft_icon_key(&self, tab: Id, cx: &App) -> Option<String> {
        self.read(cx).draft_icon_key(Some(tab))
    }
    fn launcher_mark(&self, tab: Id, color: Rgba, cx: &App) -> Option<AnyElement> {
        self.read(cx).history.contains_key(&tab).then(|| {
            Icon::new("history")
                .small()
                .stroke(2.)
                .color(color)
                .into_any_element()
        })
    }
    fn reopen(
        &self,
        root: &std::path::Path,
        tab: Id,
        item: &RetainedItem,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Rc<dyn AgentBenchItem>, String> {
        self.update(cx, |l, cx| l.reopen(root, tab, item, window, cx))
    }
    fn changed(&self, view: AgentBenchView, cx: &mut App) {
        self.update(cx, |l, cx| {
            let root_changed = l.shown.root != view.root;
            l.sync_local_roots(view.roots.clone());
            l.active_cloud_target = view
                .root
                .as_deref()
                .and_then(ConnectionTarget::cloud_project_from_tab_root)
                .map(str::to_owned)
                .or_else(|| l.pool.isolated_project());
            l.shown.root = view.root;
            l.shown.open_chats = view.open_chats;
            l.sync_history(cx);
            if root_changed {
                l.sync_launcher_context(cx);
            }
        });
    }
    fn tab_removed(&self, tab: Id, cx: &mut App) {
        self.update(cx, |l, _| {
            l.history.remove(&tab);
            l.remove_page(LauncherSlot::Tab(tab));
        });
    }
    fn shutdown(&self, cx: &mut App) {
        self.update(cx, |l, _| {
            for (_, unwatch) in l.recent_watches.drain() {
                unwatch();
            }
            l.chats.shutdown();
        });
    }
}
