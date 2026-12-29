//! First-class Agent core owned by the window (`Shell`) as a peer of the
//! Context core (`WindowSession`, `ExplorerPane`, `EditorArea`, `ContextTools`).
//!
//! Owns the multi-tab splittable [`AgentBench`], its [`AgentBenchLauncher`]
//! (holding local `AgentChats` and cloud `CloudComputerChats`), the Agent-view
//! [`Sessions`] store, and the [`AgentSidebar`]. Outer layout shells only
//! borrow these handles to place them in the active perspective.
use super::{AgentBenchLauncher, NewCloudMachine, compose};
use crate::app::{agent_sidebar::AgentSidebar, dialogs::DialogLayer, sessions::Sessions};
use crate::features::{
    agent_bench::{AgentBench, ItemKind},
    chat_session::UnifiedChatConversation,
    cloud::CloudCatalog,
    settings::{AgentRoutingPreferences, PreferencesStore, WorkspaceView},
};
use crate::workspace::Workspace;
use gpui::*;
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

/// Window-owned first-class Agent core.
pub(in crate::app) struct AgentCore {
    pub bench: Entity<AgentBench>,
    pub launcher: Entity<AgentBenchLauncher>,
    pub sessions: Entity<Sessions>,
    pub sidebar: Entity<AgentSidebar>,
    pub overview: crate::app::overview::Overview,
    /// ADE View's own "New cloud machine" modal sheet (decoupled from IDE's `CreateProject`).
    pub new_machine: Entity<NewCloudMachine>,
    /// Whether the Agent-view main-canvas `AgentBench` currently displays its
    /// Row-1 pane bar (tracked so `Shell` updates `agent_main_pane` on header
    /// changes).
    pub bench_has_header: bool,
    /// Window-local template input and the last validated view.
    pub(in crate::app) live: crate::app::template_view::Live,
    /// Shared per-frame Row-1 chrome snapshot read by `AgentBench`'s chrome provider.
    pub bench_top_state: Rc<Cell<crate::app::views::TopChromeState>>,
}

impl AgentCore {
    pub fn new(
        preferences: &Entity<PreferencesStore>,
        catalog: Entity<CloudCatalog>,
        dialogs: &Entity<DialogLayer>,
        initial_view: WorkspaceView,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let is_agent = initial_view == WorkspaceView::Agent;
        let (bench, launcher) = compose(window, cx);
        bench.update(cx, |b, cx| {
            b.set_global_tabs(is_agent);
            b.bind_templates(preferences.clone(), cx);
        });
        let store = preferences.clone();
        let catalog_for_launcher = catalog.clone();
        launcher.update(cx, |l, cx| {
            l.set_preference_store(store, cx);
            l.set_cloud_catalog(catalog_for_launcher, cx);
        });
        let sessions = cx.new(|cx| Sessions::new(bench.clone(), launcher.clone(), window, cx));
        launcher.update(cx, |l, cx| l.set_sessions(sessions.clone(), cx));
        // Settings follows the same names, marks and passive connection state
        // as the sidebar, without opening a computer when a tile is clicked.
        dialogs
            .read(cx)
            .settings
            .clone()
            .update(cx, |settings, cx| {
                let weak_launcher = launcher.downgrade();
                let weak_sessions = sessions.downgrade();
                settings.bind_computer_shelf(
                    &launcher,
                    &sessions,
                    move |ids, cx| {
                        weak_sessions
                            .upgrade()
                            .map(|s| s.read(cx).library().resolve_computer_identities(ids))
                    },
                    move |id, cx| {
                        use super::CloudConnectionState;
                        match weak_launcher.upgrade().map(|l| l.read(cx).cloud_state(id)) {
                            Some(CloudConnectionState::Live) => ("hosts.catalog.online", true),
                            Some(CloudConnectionState::Connecting { .. }) => {
                                ("hosts.sharing.connecting", false)
                            }
                            Some(CloudConnectionState::Failed(_)) => {
                                ("hosts.catalog.offline", false)
                            }
                            _ => ("ade.overview.glass.asleep", false),
                        }
                    },
                    cx,
                );
            });
        let sidebar = cx.new(|cx| {
            AgentSidebar::new(
                sessions.clone(),
                catalog.clone(),
                preferences.clone(),
                window,
                cx,
            )
        });
        let new_machine = cx.new(|cx| {
            NewCloudMachine::new(
                catalog,
                sessions.clone(),
                launcher.clone(),
                dialogs,
                window,
                cx,
            )
        });
        Self {
            bench,
            launcher,
            sessions,
            sidebar,
            overview: Default::default(),
            new_machine,
            live: Default::default(),
            bench_has_header: false,
            bench_top_state: Rc::new(Cell::new(crate::app::views::TopChromeState::default())),
        }
    }

    /// Applies Agent-specific preference slices (`hidden_agent_ids`, routing, payments).
    pub fn apply_preferences(
        &self,
        hidden: Vec<String>,
        routing: AgentRoutingPreferences,
        payments: bool,
        cx: &mut App,
    ) {
        self.launcher
            .update(cx, |l, cx| l.set_preferences(hidden, routing, payments, cx));
    }

    /// Re-reads model connection configuration across all active Agent chats.
    pub fn reload_configuration(&self, cx: &mut App) {
        self.launcher
            .update(cx, |l, cx| l.reload_model_connections(cx));
    }

    /// Switches `AgentBench` between project-scoped tabs (`Files` view) and
    /// cross-project multi-machine global tabs (`Agent` view) without
    /// interrupting sessions or tearing down warm Hubs in `MachinePool`.
    pub fn apply_workspace_view(
        &self,
        is_agent: bool,
        workspace: Option<&Arc<Workspace>>,
        cx: &mut App,
    ) {
        self.bench.update(cx, |b, _| b.set_global_tabs(is_agent));
        if is_agent {
            let local_root = workspace
                .and_then(|ws| ws.local_root())
                .map(PathBuf::from)
                .unwrap_or_else(crate::platform::paths::home_dir);
            self.launcher.update(cx, |l, cx| {
                l.ensure_local_root(local_root, cx);
                l.sync_catalog_chat_planes(cx);
            });
            self.bench.update(cx, |b, cx| b.ensure_open_tab(cx));
            if let Some(ws) = workspace
                && let Some(target) = ws.agent_target()
            {
                let project_id = target.project.clone();
                let ws_arc = ws.clone();
                self.launcher.update(cx, |l, cx| {
                    l.register_cloud_machine(target, cx);
                    l.attach_cloud_workspace(&project_id, ws_arc, cx);
                    l.begin_cloud_switch(project_id, cx);
                });
            }
        } else if let Some(ws) = workspace {
            if let Some(root) = ws.local_root() {
                let root = root.to_owned();
                self.launcher.update(cx, |l, cx| l.show_local(root, cx));
            } else if let Some(target) = ws.agent_target() {
                let project_id = target.project.clone();
                let ws_arc = ws.clone();
                self.launcher.update(cx, |l, cx| {
                    l.show_hosted(target, cx);
                    l.attach_cloud_workspace(&project_id, ws_arc, cx);
                });
            }
        }
        self.bench.update(cx, |_, cx| cx.notify());
    }

    /// Binds `AgentBench` to a newly entered local or hosted project.
    /// In ADE View (`is_agent == true`), registers Cloud Machines into
    /// `MachinePool` and authorizes local roots without tearing down or
    /// switching away from active multi-machine tabs.
    pub fn enter_workspace(&self, workspace: &Arc<Workspace>, is_agent: bool, cx: &mut App) {
        if is_agent {
            if let Some(root) = workspace.local_root() {
                let root = root.to_owned();
                self.launcher
                    .update(cx, |l, cx| l.ensure_local_root(root, cx));
            } else if let Some(target) = workspace.agent_target() {
                let project_id = target.project.clone();
                let ws_arc = workspace.clone();
                self.launcher.update(cx, |l, cx| {
                    l.register_cloud_machine(target, cx);
                    l.attach_cloud_workspace(&project_id, ws_arc, cx);
                });
            }
            return;
        }
        if let Some(root) = workspace.local_root() {
            let root = root.to_owned();
            self.launcher.update(cx, |l, cx| l.show_local(root, cx));
        } else if let Some(target) = workspace.agent_target() {
            let project_id = target.project.clone();
            let ws_arc = workspace.clone();
            self.launcher.update(cx, |l, cx| {
                l.show_hosted(target, cx);
                l.attach_cloud_workspace(&project_id, ws_arc, cx);
            });
        }
    }

    /// Revokes every warm Cloud Hub in `MachinePool` (e.g. when Cloud authority
    /// is revoked on sign-out) and closes open Cloud tabs cleanly.
    pub fn leave_hosted(&self, cx: &mut App) {
        self.launcher.update(cx, |l, cx| l.clear_cloud_pool(cx));
    }

    /// Binds `AgentBench` to an HTML File Mode window's parent folder.
    pub fn enter_file_mode(&self, root: PathBuf, cx: &mut App) {
        self.bench.update(cx, |b, cx| {
            b.set_global_tabs(false);
            b.set_top_chrome(None, cx);
        });
        self.launcher.update(cx, |l, cx| l.show_local(root, cx));
    }

    /// Ensures an active `ItemKind::Chat` tab is open and returns its unified
    /// conversation view (works uniformly across Local, Remote, and Cloud tabs).
    pub fn ensure_active_chat(
        bench: &Entity<AgentBench>,
        launcher: &Entity<AgentBenchLauncher>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<UnifiedChatConversation>> {
        let (existing, slot) =
            bench.update(cx, |b, cx| b.ensure_item_view(ItemKind::Chat, window, cx));
        if let Some(view) = existing {
            return view.downcast::<UnifiedChatConversation>().ok();
        }
        let (group, launcher_tab) = slot?;
        launcher.update(cx, |l, cx| {
            l.launch_preferred_chat(group, launcher_tab, window, cx)
        });
        bench
            .read(cx)
            .active_item_view(ItemKind::Chat)?
            .downcast::<UnifiedChatConversation>()
            .ok()
    }

    /// Launches a fresh local Agent chat tab on `runtime_id`.
    pub fn launch_local_agent(&self, runtime_id: &str, window: &mut Window, cx: &mut App) {
        if let Some((group, tab)) = self.bench.update(cx, |b, cx| b.prepare_launch_slot(cx)) {
            self.launcher.update(cx, |l, cx| {
                l.launch_runtime_chat(group, tab, runtime_id, window, cx)
            });
        }
    }

    /// Launches a seeded local Agent chat tab on `runtime_id`.
    pub fn launch_agent_start(
        &self,
        runtime_id: &str,
        prompt: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((group, tab)) = self.bench.update(cx, |b, cx| b.prepare_launch_slot(cx)) {
            self.launcher.update(cx, |l, cx| {
                l.launch_seeded_runtime_chat(group, tab, runtime_id, prompt, window, cx)
            });
        }
    }

    /// Opens a hosted Cloud Agent conversation in `AgentBench`.
    pub fn open_hosted_session(&self, session: String, window: &mut Window, cx: &mut App) {
        self.launcher
            .update(cx, |l, cx| l.open_hosted_session(session, window, cx));
    }

    /// Retires every live Agent / terminal session owned by this window.
    pub fn shutdown(&self, cx: &mut App) {
        self.bench.update(cx, |b, cx| b.shutdown(cx));
    }
}
