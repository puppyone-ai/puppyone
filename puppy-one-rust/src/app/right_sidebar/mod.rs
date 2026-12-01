//! Right sidebar owner supporting two distinct outer shells over shared kernels:
//! - `WorkspaceView::Files`: Puppy One's right sidebar (`Agent` workbench,
//!   `Changes / History`, `CloudHistory`, `HostTools`).
//! - `WorkspaceView::Agent`: Puppy Two's on-demand Inspector Drawer
//!   (`Files`, `Preview`, `Changes / History`, `HostTools`) while the Agent
//!   [`Workbench`] renders on the main canvas.
//!
//! [`RightSidebar`] is an entity. Whether the sidebar is open, and how wide,
//! is owned by [`super::panes::PaneLayout`]. Each surface takes its own part of
//! preferences; what a surface asks of the window leaves as a [`SidebarEvent`].
mod inspector;
pub(crate) mod launcher;

pub(in crate::app) use inspector::INSPECTOR_HEADER_HEIGHT;

use super::{
    editor_area::EditorArea,
    explorer::Explorer,
    panes::PaneLayout,
    session::DocumentSession,
};
use crate::features::settings::{
    Page, Preferences, PreferencesStore, RightSidebarSurface, WorkspaceView, observe_slice,
};
use crate::features::source_control::{
    CloudHistory, CloudHistoryEvent, SourceControl, SourceControlEvent,
};
use crate::features::workbench::{Workbench, WorkbenchEvent};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::path::PathBuf;

/// The surface the right sidebar shows, or shows when it reopens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Surface {
    /// The auxiliary workbench: Agent chats and terminals (`chat`, Files view & File Mode).
    #[default]
    Agent,
    /// Cloud drive / local folder file tree (`Explorer`, Agent view Inspector Drawer).
    Files,
    /// Opened document preview & live editor (`EditorArea`, Agent view Inspector Drawer).
    Preview,
    /// Changes, or History inside it (`changes` / `history`).
    Git,
    /// A hosted Project's History (`CloudWorkspaceHistorySidebar`).
    CloudHistory,
    /// What runs on the other computer for its folder (`desktop-host-tools`).
    HostTools,
}

/// What a surface asks of the window.
pub(super) enum SidebarEvent {
    /// Changes "Open file" (`onOpenFile`), a path in the project.
    OpenFile(PathBuf),
    /// `handleAgentOpenFile`: a path the Agent named in `root`.
    OpenAgentFile { root: PathBuf, path: String },
    /// `openSettingsDialog(page)`.
    OpenSettings(Page),
    /// A hosted run's changes were accepted.
    CloudPublished,
    /// A Changes operation failed, or its failure was dismissed.
    GitFailure,
    /// The backup card's Publish (`cloudBackup.start`).
    BackUpToCloud,
    /// Drawer or History closed itself: the window takes the focus back.
    Closed,
    /// Active tab in Agent view belongs to a different local project:
    /// quietly sync the window's file workspace root without disturbing tabs.
    ActiveProjectChanged(PathBuf),
}

/// The parts of the preferences the surfaces show.
#[derive(Clone, PartialEq)]
struct Shown {
    hidden: Vec<String>,
    routing: crate::features::settings::AgentRoutingPreferences,
    payments: bool,
    layout: crate::features::settings::GitSidebarLayout,
    icons: String,
    hidden_header: bool,
}
impl Shown {
    fn of(p: &Preferences) -> Self {
        Self {
            hidden: p.local_agents.hidden_agent_ids.clone(),
            routing: p.agent_routing.clone(),
            payments: p.experimental.payments,
            layout: p.git_sidebar_layout,
            icons: p.file_icon_theme.clone(),
            hidden_header: p.experimental.hidden_header,
        }
    }
}

pub(super) struct RightSidebar {
    pub workbench: Entity<Workbench>,
    /// The workbench's launcher and the contributions it creates from.
    pub launcher: Entity<launcher::WorkbenchLauncher>,
    pub source_control: Entity<SourceControl>,
    pub cloud_history: Entity<CloudHistory>,
    pub host_tools: Entity<crate::features::hosts::HostTools>,
    pub(super) explorer: Entity<Explorer>,
    pub(super) editor: Entity<EditorArea>,
    pub(super) docs: Entity<DocumentSession>,
    preferences: Entity<PreferencesStore>,
    panes: Entity<PaneLayout>,
    view: WorkspaceView,
    surface: Surface,
    /// Saved right-sidebar state per outer view so toggling `Files` ↔ `Agent`
    /// restores each shell's own drawer state without cross-contaminating.
    files_right_open: bool,
    files_surface: Surface,
    agent_right_open: bool,
    pub(super) agent_surface: Surface,
    /// Current hosted Cloud project id, if any (drives the Inspector Changes/History tab).
    pub(super) hosted_project: Option<String>,
    /// Whether the window is currently showing Homepage.
    home_visible: bool,
    /// The stored surface has been applied (once, when preferences load).
    restored: bool,
    file_mode: bool,
}
impl EventEmitter<SidebarEvent> for RightSidebar {}

impl RightSidebar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        surface: Surface,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        explorer: Entity<Explorer>,
        editor: Entity<EditorArea>,
        docs: Entity<DocumentSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_view = preferences.read(cx).state.workspace_view;
        let is_agent = initial_view == WorkspaceView::Agent;
        let (workbench, launcher) = launcher::compose(window, cx);
        workbench.update(cx, |w, _| w.set_global_tabs(is_agent));
        let source_control = cx.new(|cx| SourceControl::new(window, cx));
        let cloud_history = cx.new(CloudHistory::new);
        let host_tools = cx.new(|cx| crate::features::hosts::HostTools::new(window, cx));
        cx.observe(&host_tools, |_, _, cx| cx.notify()).detach();
        cx.observe(&docs, |_, _, cx| cx.notify()).detach();
        explorer.update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        editor.update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        let store = preferences.clone();
        launcher.update(cx, |launcher, cx| launcher.set_preference_store(store, cx));
        cx.subscribe(&launcher, |_, _, event, cx| match event {
            launcher::LauncherEvent::CloudPublished => cx.emit(SidebarEvent::CloudPublished),
        })
        .detach();
        cx.subscribe(&workbench, |s, _, event, cx| match event {
            WorkbenchEvent::OpenModelConnections => {
                cx.emit(SidebarEvent::OpenSettings(Page::ModelConnections))
            }
            WorkbenchEvent::OpenAccount => cx.emit(SidebarEvent::OpenSettings(Page::Account)),
            WorkbenchEvent::OpenAgentFile { root, path } => cx.emit(SidebarEvent::OpenAgentFile {
                root: root.clone(),
                path: path.clone(),
            }),
            WorkbenchEvent::ClosedLastTab => {
                if s.is_agent_shell() {
                    // Main Agent canvas always keeps a fresh New thread composer ready.
                    s.workbench.update(cx, |w, cx| w.ensure_open_tab(cx));
                } else {
                    s.collapse(cx);
                    cx.emit(SidebarEvent::Closed);
                }
            }
            WorkbenchEvent::ActiveProjectChanged(root) => {
                if s.is_agent_shell() && s.hosted_project.is_none() {
                    cx.emit(SidebarEvent::ActiveProjectChanged(root.clone()));
                }
            }
            // The Agent sidebar arranges panes and cards.
            WorkbenchEvent::PaneDropped { .. }
            | WorkbenchEvent::CardDropped { .. }
            | WorkbenchEvent::TakeOut(_)
            | WorkbenchEvent::NewBeside(_)
            | WorkbenchEvent::CloseTerminal(_)
            | WorkbenchEvent::GlobalTabClosed(_)
            | WorkbenchEvent::GlobalPanesResized => {}
        })
        .detach();
        // History and Back store the surface (`rightSidebarSurface`).
        cx.subscribe(&source_control, |s, _, event, cx| match event {
            SourceControlEvent::OpenFile(path) => {
                cx.emit(SidebarEvent::OpenFile(PathBuf::from(path)))
            }
            SourceControlEvent::Surface => s.store(cx),
            SourceControlEvent::Failure => cx.emit(SidebarEvent::GitFailure),
            SourceControlEvent::BackUpToCloud => cx.emit(SidebarEvent::BackUpToCloud),
        })
        .detach();
        // History's Close and Back leave the sidebar closed on the workbench.
        cx.subscribe(&cloud_history, |s, _, event, cx| {
            let CloudHistoryEvent::Close = event;
            s.close_cloud_history(cx);
            cx.emit(SidebarEvent::Closed);
        })
        .detach();
        cx.observe(&source_control, |_, _, cx| cx.notify()).detach();
        cx.observe(&panes, |s, _, cx| {
            if !s.shows(Surface::Git, cx) {
                s.source_control
                    .update(cx, |git, cx| git.cancel_panel_resize(cx));
            }
            s.sync_workbench_visibility(cx);
        })
        .detach();
        // A surface change notifies the sidebar itself.
        let this = cx.entity();
        cx.observe(&this, |s, _, cx| s.sync_workbench_visibility(cx))
            .detach();
        // Each surface takes its part of the preferences when it changes.
        observe_slice(
            &preferences,
            |store| Shown::of(&store.state),
            |s: &mut Self, shown, cx| s.show(shown, cx),
            cx,
        )
        .detach();
        // The surface the closed sidebar opens on, once the stored one loads.
        cx.observe(&preferences, |s, preferences, cx| {
            let store = preferences.read(cx);
            if store.loaded {
                let surface = store.state.right_sidebar_surface;
                s.restore(surface, cx);
            }
        })
        .detach();
        let initial_surface = if is_agent && surface == Surface::Agent {
            Surface::Files
        } else {
            surface
        };
        let initial_open = panes.read(cx).right().open;
        let mut sidebar = Self {
            workbench,
            launcher,
            source_control,
            cloud_history,
            host_tools,
            explorer,
            editor,
            docs,
            preferences: preferences.clone(),
            panes,
            view: initial_view,
            surface: initial_surface,
            files_right_open: if is_agent { false } else { initial_open },
            files_surface: Surface::Agent,
            agent_right_open: if is_agent { initial_open } else { false },
            agent_surface: Surface::Files,
            hosted_project: None,
            home_visible: false,
            restored: false,
            file_mode: false,
        };
        let shown = Shown::of(&preferences.read(cx).state);
        sidebar.show(&shown, cx);
        if preferences.read(cx).loaded && matches!(surface, Surface::Agent | Surface::Files) {
            let stored = preferences.read(cx).state.right_sidebar_surface;
            sidebar.restore(stored, cx);
        }
        sidebar.sync_workbench_visibility(cx);
        sidebar
    }

    /// Whether the right sidebar is currently rendering Puppy Two's Agent-view
    /// Inspector Drawer shell rather than Puppy One's Files-view shell.
    pub(super) fn is_agent_shell(&self) -> bool {
        !self.file_mode && self.view == WorkspaceView::Agent
    }

    /// Switches between the `Files` outer shell and the `Agent` outer shell
    /// while keeping all shared kernel entities (`Workbench`, `Explorer`,
    /// `EditorArea`, `SourceControl`) alive.
    pub fn set_workspace_view(
        &mut self,
        view: WorkspaceView,
        workspace: Option<&crate::workspace::Workspace>,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode || self.view == view {
            return;
        }
        let currently_open = self.open(cx);
        match self.view {
            WorkspaceView::Files => {
                self.files_right_open = currently_open;
                self.files_surface = match self.surface {
                    Surface::Files | Surface::Preview => Surface::Agent,
                    other => other,
                };
            }
            WorkspaceView::Agent => {
                self.agent_right_open = currently_open;
                self.agent_surface = match self.surface {
                    Surface::Agent | Surface::HostTools => Surface::Files,
                    other => other,
                };
            }
        }
        self.view = view;
        let is_agent = view == WorkspaceView::Agent;
        self.explorer
            .update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        self.editor
            .update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        self.workbench.update(cx, |w, _| w.set_global_tabs(is_agent));
        if is_agent {
            if let Some(target) = workspace.and_then(|ws| ws.agent_target()) {
                self.hosted_project = Some(target.project.clone());
                self.launcher.update(cx, |l, cx| l.show_hosted(target, cx));
            } else {
                let root = workspace
                    .and_then(|ws| ws.local_root())
                    .map(PathBuf::from)
                    .unwrap_or_else(crate::platform::paths::home_dir);
                self.launcher.update(cx, |l, cx| l.show_local(root, cx));
            }
            self.surface = match self.agent_surface {
                Surface::Agent | Surface::HostTools => Surface::Files,
                other => other,
            };
            self.set_open(self.agent_right_open, cx);
        } else {
            if let Some(ws) = workspace {
                if let Some(root) = ws.local_root() {
                    let root = root.to_owned();
                    self.launcher
                        .update(cx, |l, cx| l.show_local(root.clone(), cx));
                    self.source_control
                        .update(cx, |s, cx| s.set_workspace(root, cx));
                } else if let Some(target) = ws.agent_target() {
                    self.launcher.update(cx, |l, cx| l.show_hosted(target, cx));
                }
            }
            self.surface = match self.files_surface {
                Surface::Files | Surface::Preview => Surface::Agent,
                other => other,
            };
            self.set_open(self.files_right_open, cx);
        }
        self.workbench.update(cx, |_, cx| cx.notify());
        self.sync_workbench_visibility(cx);
        cx.notify();
    }

    /// Updates whether the Homepage covers the window and tracks the hosted
    /// Cloud project id for the Agent-view Inspector Drawer's Changes/History tab.
    pub fn set_window_context(
        &mut self,
        home_visible: bool,
        hosted_project: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let changed = self.home_visible != home_visible || self.hosted_project != hosted_project;
        self.home_visible = home_visible;
        self.hosted_project = hosted_project;
        if changed {
            self.sync_workbench_visibility(cx);
            cx.notify();
        }
    }

    /// `AuxiliaryPanelHost`'s `contentVisible`: in `Files` view (and File Mode)
    /// the workbench presents its items only while the open right sidebar shows
    /// it; in `Agent` view it lives on the main canvas and stays live whenever
    /// Homepage is hidden.
    fn sync_workbench_visibility(&self, cx: &mut App) {
        let visible = if self.is_agent_shell() {
            !self.home_visible
        } else {
            self.shows(Surface::Agent, cx)
        };
        self.workbench.update(cx, |w, cx| {
            w.set_content_visible(visible, cx);
            if visible {
                w.ensure_open_tab(cx);
            }
        });
    }

    fn show(&mut self, shown: &Shown, cx: &mut Context<Self>) {
        let Shown {
            hidden,
            routing,
            payments,
            layout,
            icons,
            hidden_header: _,
        } = shown.clone();
        self.launcher
            .update(cx, |l, cx| l.set_preferences(hidden, routing, payments, cx));
        let history_icons = icons.clone();
        self.cloud_history
            .update(cx, |h, cx| h.set_icon_theme(history_icons, cx));
        self.source_control
            .update(cx, |s, cx| s.set_presentation(layout, icons, cx));
        cx.notify();
    }

    /// Unified background ground for the right column so the Agent-view
    /// Inspector Drawer header blends seamlessly with its active surface below
    /// (canvas for Preview, auxiliary ground for Files / Changes / Files view).
    pub(in crate::app) fn surface_bg(&self, cx: &App) -> Rgba {
        let t = cx.palette();
        if self.is_agent_shell() && self.surface == Surface::Preview {
            t.canvas
        } else {
            t.auxiliary()
        }
    }

    pub(super) fn open(&self, cx: &App) -> bool {
        self.panes.read(cx).right().open
    }

    pub(super) fn set_open(&self, open: bool, cx: &mut App) {
        if !open || self.surface != Surface::Git {
            self.source_control
                .update(cx, |git, cx| git.cancel_panel_resize(cx));
        }
        self.panes.update(cx, |p, cx| p.set_right_open(open, cx));
    }

    /// The sidebar, open or not, shows `surface`.
    #[cfg(test)]
    pub fn is(&self, surface: Surface) -> bool {
        self.surface == surface
    }

    /// The sidebar is open on `surface`.
    pub fn shows(&self, surface: Surface, cx: &App) -> bool {
        self.open(cx) && self.surface == surface
    }

    /// A project was entered: a local folder's Agent and Git, or a hosted
    /// Project's own Agent (`CloudAgentSidebar`), not this machine's.
    pub fn enter(&mut self, workspace: &crate::workspace::Workspace, cx: &mut Context<Self>) {
        if let Some(root) = workspace.local_root() {
            let root = root.to_owned();
            self.hosted_project = None;
            self.launcher
                .update(cx, |s, cx| s.show_local(root.clone(), cx));
            self.source_control
                .update(cx, |s, cx| s.set_workspace(root, cx));
        } else if let Some(target) = workspace.agent_target() {
            self.hosted_project = Some(target.project.clone());
            self.launcher.update(cx, |s, cx| s.show_hosted(target, cx));
        }
        self.sync_workbench_visibility(cx);
        cx.notify();
    }

    /// Model connections changed: every Agent chat rereads them.
    pub fn reload_agent_configuration(&self, cx: &mut App) {
        self.launcher
            .update(cx, |l, cx| l.reload_model_connections(cx));
    }

    /// Binds only the local Agent workbench to an HTML File Mode window's
    /// parent folder (never Git source control or stored surface switches).
    pub fn enter_file_mode(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.workbench.update(cx, |w, _| w.set_global_tabs(false));
        self.explorer
            .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
        self.editor
            .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
        self.source_control
            .update(cx, |git, cx| git.cancel_panel_resize(cx));
        self.file_mode = true;
        self.restored = true;
        self.surface = Surface::Agent;
        self.launcher.update(cx, |l, cx| l.show_local(root, cx));
        self.sync_workbench_visibility(cx);
        cx.notify();
    }

    /// Ensures an active `ItemKind::Chat` tab is open in the current project
    /// and returns its [`crate::features::desktop_agent::AgentChatTabPanel`].
    pub fn ensure_active_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::features::desktop_agent::AgentChatTabPanel>> {
        use crate::features::desktop_agent::AgentChatTabPanel;
        use crate::features::workbench::ItemKind;
        let (existing, slot) = self
            .workbench
            .update(cx, |w, cx| w.ensure_item_view(ItemKind::Chat, window, cx));
        if let Some(view) = existing {
            return view.downcast::<AgentChatTabPanel>().ok();
        }
        let (group, launcher_tab) = slot?;
        self.launcher.update(cx, |l, cx| {
            l.launch_preferred_chat(group, launcher_tab, window, cx)
        });
        self.workbench
            .read(cx)
            .active_item_view(ItemKind::Chat)?
            .downcast::<AgentChatTabPanel>()
            .ok()
    }

    /// Opens the Agent workbench surface and launches a fresh local Agent chat
    /// tab on `runtime_id` (used by the empty-project start view).
    pub fn launch_local_agent(
        &mut self,
        runtime_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_agent_shell() {
            self.surface = Surface::Agent;
            self.store(cx);
            self.set_open(true, cx);
        }
        if let Some((group, tab)) = self.workbench.update(cx, |w, cx| w.prepare_launch_slot(cx)) {
            self.launcher.update(cx, |l, cx| {
                l.launch_runtime_chat(group, tab, runtime_id, window, cx)
            });
        }
        cx.notify();
    }

    /// Opens the Agent workbench surface and launches a seeded local Agent chat
    /// tab on `runtime_id` for a project started from `AgentProjectStartDialog`.
    pub fn launch_agent_start(
        &mut self,
        runtime_id: &str,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_agent_shell() {
            self.surface = Surface::Agent;
            self.store(cx);
            self.set_open(true, cx);
        }
        if let Some((group, tab)) = self.workbench.update(cx, |w, cx| w.prepare_launch_slot(cx)) {
            self.launcher.update(cx, |l, cx| {
                l.launch_seeded_runtime_chat(group, tab, runtime_id, prompt, window, cx)
            });
        }
        cx.notify();
    }

    /// A link's hosted Agent conversation: opens in the Agent workbench.
    pub fn open_hosted_session(
        &mut self,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_agent_shell() {
            self.surface = Surface::Agent;
            self.store(cx);
            self.set_open(true, cx);
        }
        self.launcher
            .update(cx, |l, cx| l.open_hosted_session(session, window, cx));
        cx.notify();
    }

    // ------------------------------------------------------- Header entries
    /// ⌘J (`ToggleRightSidebar`):
    /// - In `Files` view (or File Mode): close the Agent workbench when it
    ///   shows, else reveal it.
    /// - In `Agent` view: toggle the right Inspector Drawer on its active
    ///   surface (defaulting to `Files`).
    pub fn toggle_agent(&mut self, cx: &mut Context<Self>) {
        if self.is_agent_shell() {
            if self.open(cx) {
                return self.set_open(false, cx);
            }
            if matches!(self.surface, Surface::Agent | Surface::HostTools) {
                self.surface = Surface::Files;
            }
            self.set_open(true, cx);
            cx.notify();
            return;
        }
        if self.open(cx) && self.surface == Surface::Agent {
            return self.set_open(false, cx);
        }
        self.surface = Surface::Agent;
        self.store(cx);
        self.set_open(true, cx);
        self.workbench.update(cx, |w, cx| {
            w.set_content_visible(true, cx);
            w.ensure_open_tab(cx);
        });
        cx.notify();
    }

    /// Focuses the active workbench chat or launcher composer when visible in
    /// the right sidebar (`Files` view / File Mode).
    pub fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_agent_shell() && self.shows(Surface::Agent, cx) {
            self.workbench
                .update(cx, |w, cx| w.focus_active(window, cx));
        }
    }

    /// The Changes entry (`useGitPresentation.toggle`): close Git when it
    /// shows (Changes or History), else reveal the Changes list.
    pub fn toggle_git(&mut self, cx: &mut Context<Self>) {
        if self.open(cx) && self.surface == Surface::Git {
            return self.set_open(false, cx);
        }
        self.surface = Surface::Git;
        self.source_control.update(cx, |s, cx| {
            s.show_changes(cx);
            s.refresh(cx);
        });
        self.store(cx);
        self.set_open(true, cx);
        cx.notify();
    }

    /// The Cloud Header's History: close it when it shows, else open it on
    /// `project`. Returns whether the sidebar is open.
    pub fn toggle_cloud_history(&mut self, project: &str, cx: &mut Context<Self>) -> bool {
        let open = if self.open(cx) && self.surface == Surface::CloudHistory {
            self.cloud_history.update(cx, |h, cx| h.close(cx));
            false
        } else {
            self.surface = Surface::CloudHistory;
            self.cloud_history.update(cx, |h, cx| h.open(project, cx))
        };
        self.set_open(open, cx);
        cx.notify();
        open
    }

    /// A tool of the other computer's folder: close it when it shows, else
    /// show it (`DeviceFolderHeaderActions`).
    pub fn toggle_host_tool(
        &mut self,
        tool: crate::features::hosts::Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shows_host_tool(tool, cx) {
            return self.set_open(false, cx);
        }
        let shown = self.host_tools.update(cx, |h, cx| h.show(tool, window, cx));
        if shown {
            self.surface = Surface::HostTools;
            self.set_open(true, cx);
        }
        cx.notify();
    }

    pub fn shows_host_tool(&self, tool: crate::features::hosts::Tool, cx: &App) -> bool {
        self.shows(Surface::HostTools, cx) && self.host_tools.read(cx).tool == Some(tool)
    }

    /// The other computer's folder left: its tools close with it.
    pub fn leave_host_tools(&mut self, cx: &mut Context<Self>) {
        if self.surface == Surface::HostTools {
            self.set_open(false, cx);
            self.surface = if self.is_agent_shell() {
                Surface::Files
            } else {
                Surface::Agent
            };
        }
    }

    /// History closed itself (Close, Back): the sidebar closes on it and
    /// its reads go.
    pub fn close_cloud_history(&mut self, cx: &mut Context<Self>) {
        if self.surface == Surface::CloudHistory {
            self.set_open(false, cx);
        }
        self.cloud_history.update(cx, |h, cx| h.close(cx));
    }

    /// `closeWorkspaceSidebars`: the sidebar collapses; drafts, widths and
    /// sessions stay.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        if self.surface == Surface::CloudHistory {
            self.cloud_history.update(cx, |h, cx| h.close(cx));
        }
        self.set_open(false, cx);
    }

    /// Pulled out from the window edge, the sidebar opens on its surface; a
    /// hosted Project's History only opens from its Header entry.
    pub fn pulled_out(&mut self) {
        if self.is_agent_shell() {
            if matches!(
                self.surface,
                Surface::CloudHistory | Surface::HostTools | Surface::Agent
            ) {
                self.surface = Surface::Files;
            }
        } else if matches!(
            self.surface,
            Surface::CloudHistory | Surface::HostTools | Surface::Files | Surface::Preview
        ) {
            self.surface = Surface::Agent;
        }
    }

    /// `useCloudWorkspaceSidebar`: History lives only in the scope it opened
    /// in (Project, account, session generation, API) and only while the
    /// sidebar is open; out of it, it closes (its reads are gone).
    pub fn guard_cloud_history(&mut self, project: Option<&str>, cx: &mut Context<Self>) {
        let open = self.open(cx);
        if self.surface != Surface::CloudHistory || !(open || self.cloud_history.read(cx).is_open())
        {
            return;
        }
        if open && self.cloud_history.read(cx).matches(project, cx) {
            return;
        }
        self.cloud_history.update(cx, |h, cx| h.close(cx));
        self.set_open(false, cx);
    }

    // ------------------------------------------------------- stored surface
    /// `rightSidebarSurface` as stored: History while Changes shows it. A
    /// hosted Project's History is not a stored surface.
    pub fn stored(&self, cx: &App) -> Option<RightSidebarSurface> {
        match self.surface {
            Surface::Agent | Surface::Files | Surface::Preview => Some(RightSidebarSurface::Chat),
            Surface::Git if self.source_control.read(cx).history_open() => {
                Some(RightSidebarSurface::History)
            }
            Surface::Git => Some(RightSidebarSurface::Changes),
            Surface::CloudHistory | Surface::HostTools => None,
        }
    }

    /// Store the surface (`setRightSidebarSurface`).
    pub fn store(&self, cx: &mut App) {
        if self.file_mode {
            return;
        }
        let Some(surface) = self.stored(cx) else {
            return;
        };
        self.preferences.update(cx, |store, cx| {
            store.change(|p| p.right_sidebar_surface = surface, cx)
        });
    }

    /// The stored surface arriving (`readInitialRightSidebarSurface`): once,
    /// and only onto a closed sidebar; later loads are this window's own
    /// writes.
    pub(super) fn restore(&mut self, stored: RightSidebarSurface, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.restored, true) || self.open(cx) {
            return;
        }
        let default_primary = if self.is_agent_shell() {
            Surface::Files
        } else {
            Surface::Agent
        };
        self.surface = match stored {
            RightSidebarSurface::Chat => default_primary,
            RightSidebarSurface::Changes | RightSidebarSurface::History => Surface::Git,
        };
        let history = stored == RightSidebarSurface::History;
        self.source_control
            .update(cx, |s, cx| s.restore_history(history, cx));
        cx.notify();
    }

    /// Outer right-sidebar shell for `WorkspaceView::Files` (and HTML File
    /// Mode): Puppy One's native auxiliary panel (`Workbench` / `SourceControl`
    /// / `CloudHistory` / `HostTools`).
    fn render_files_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        use super::fill;
        let content = match self.surface {
            Surface::Git => self
                .source_control
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::CloudHistory => self.cloud_history.clone().cached(fill()).into_any_element(),
            Surface::HostTools => self.host_tools.clone().into_any_element(),
            Surface::Agent | Surface::Files | Surface::Preview => {
                self.workbench.clone().cached(fill()).into_any_element()
            }
        };
        div()
            .id("files-right-sidebar")
            .debug_selector(|| "files-right-sidebar".into())
            .size_full()
            .bg(cx.palette().auxiliary())
            .child(content)
            .into_any_element()
    }
}

impl Render for RightSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_agent_shell() {
            self.render_agent_inspector(cx)
        } else {
            self.render_files_shell(cx)
        }
    }
}
