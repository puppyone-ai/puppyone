//! Outer right-column slot coordinator dispatching between two distinct right
//! layout shells over **borrowed** handles to the window's first-class Context
//! and Agent cores:
//! - [`FilesRightShell`] (`WorkspaceView::Files` and HTML File Mode): renders
//!   `AgentBench`, `SourceControl`, `CloudHistory`, and `ComputerTools`.
//! - [`ContextDrawer`] (`WorkspaceView::Agent`): renders the computer drawer
//!   (`[Computer | Phone] above [Files | Screen]`) over
//!   `Explorer`, `EditorArea`, `MachineScreen`, `SourceControl`, `CloudHistory`,
//!   and `ComputerTools`.
//!
//! [`RightSidebar`] owns **no** kernel entities (`AgentBench`, `Explorer`,
//! `EditorArea`, `MachineScreen`, `SourceControl`, `CloudHistory`, `ComputerTools`
//! all live as first-class cores on `Shell`). Whether the right column is open
//! and how wide is owned by [`super::panes::PaneLayout`].
//!
//! While the left sidebar lists the computers, the column looks at any of them
//! instead of following the chat ([`computers`]).
mod attached_devices;
pub(in crate::app) use attached_devices::AttachedCard;
mod browser;
mod computers;
mod context_drawer;
mod files_browser;
mod files_shell;
mod navigation;

pub(in crate::app) use computers::{Look, Place, screen_offered};
pub(in crate::app) use context_drawer::{
    ActiveComputerBadge, PanelHeader, collapse_button, inspector_header_height, panel_button,
    local_phone_saved, panel_tab, phone_mark, PhonePreview,
};
pub(in crate::app) use files_browser::{FilesBrowser, file_control, grid_row};

use super::{context::ContextHandles, panes::PaneLayout};
use crate::features::{
    agent_bench::AgentBench,
    settings::{Page, PreferencesStore, RightSidebarSurface, WorkspaceView},
    source_control::{CloudHistoryEvent, SourceControlEvent},
};
use crate::ui::appearance::ActiveAppearance;
use context_drawer::{ContextDrawer, ContextDrawerEvent};
use files_shell::FilesRightShell;
use gpui::{prelude::*, *};
use std::path::PathBuf;

/// The surface the right column shows, or shows when it reopens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Surface {
    /// `AgentBench`: Agent chats and terminals (`chat`, Files view & File Mode).
    #[default]
    Agent,
    /// Cloud drive / local folder file tree (`Explorer`, ADE View `Files` resource).
    Files,
    /// Opened document preview & live editor (`EditorArea`, nested inside ADE View `Files`).
    Preview,
    /// Embedded live web browser preview (`BrowserPane`, opened by clicking URL chips in ADE Chat).
    Browser,
    /// Live Cloud Computer / local Computer Mode desktop (`MachineScreen`, ADE View `Screen` resource).
    Screen,
    /// Changes, or History inside it (`changes` / `history`).
    Git,
    /// A hosted Project's History (`CloudWorkspaceHistorySidebar`).
    CloudHistory,
    /// Inline computer overview & settings tab (`Settings` in ADE Context Drawer).
    ComputerSettings,
    /// What runs on the other computer for its folder (`desktop-host-tools`).
    ComputerTools,
}

impl Surface {
    /// Maps this right-column surface to the core wake-policy surface kind.
    pub(super) const fn compute_surface(
        self,
    ) -> po_client::application::account::wake_policy::ComputeSurface {
        use po_client::application::account::wake_policy::ComputeSurface;
        match self {
            Self::Agent => ComputeSurface::ChatHistory,
            Self::Files => ComputeSurface::Files,
            Self::Preview => ComputeSurface::Preview,
            Self::Browser => ComputeSurface::Browser,
            Self::Screen => ComputeSurface::Screen,
            Self::Git => ComputeSurface::Git,
            Self::CloudHistory => ComputeSurface::CloudHistory,
            Self::ComputerSettings => ComputeSurface::Settings,
            Self::ComputerTools => ComputeSurface::ComputerTools,
        }
    }

    /// Initial right-column surface from `PUPPYONE_CAPTURE_SURFACE` (defaults to `Agent`).
    pub(super) fn from_capture_env() -> Self {
        match std::env::var("PUPPYONE_CAPTURE_SURFACE").as_deref() {
            Ok("changes") => Self::Git,
            Ok("preview") => Self::Preview,
            Ok("files") => Self::Files,
            Ok("screen") => Self::Screen,
            Ok("settings") => Self::ComputerSettings,
            _ => Self::Agent,
        }
    }
}

/// What a right-column surface asks of the window.
pub(super) enum SidebarEvent {
    AddPhone,
    /// Changes "Open file" (`onOpenFile`), a path in the project.
    OpenFile(PathBuf),
    ChooseRemoteFolder {
        device: String,
        at: Point<Pixels>,
    },
    ConnectChatApp {
        project: String,
    },
    /// Open a Settings page (e.g. Cloud Computer from the Screen resource empty state).
    OpenSettings(Page),
    /// A Changes operation failed, or its failure was dismissed.
    GitFailure,
    /// Permanent delete confirmation requested from a Cloud Computer's inline Settings.
    DeleteCloudComputer {
        management: crate::features::cloud::Management,
        name: String,
    },
    /// The Screen tab on Home's temporary file view points to the chat machine.
    FocusChatScreen,
    /// Drawer or History closed itself: the window takes the focus back.
    Closed,
    /// ADE View opened or switched to a compute-dependent right-drawer surface
    /// (`Files`, `Preview`, `Screen`, or `CloudHistory`) so the shell's
    /// `IntentWakeRouter` can wake a sleeping Cloud Machine on demand.
    ComputeSurfaceOpened,
    /// This side goes to a computer's folder, and shows it. The chat stays
    /// where it is.
    OpenComputerFiles {
        machine: super::sessions::Machine,
        show: bool,
    },
    /// This side has no folder of its own any more: back to the chat's.
    FollowChat,
}

/// Single authoritative hosted-project state shared across `RightSidebar`,
/// `ContextDrawer`, and `FilesBrowser` (eliminates mirrored `hosted_project`
/// copies and manual `set_hosted_project` fan-out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ActiveDrawerHost {
    pub project: Option<String>,
    /// The computer and folder this side opened for itself. Without one it
    /// shows the chat's.
    pub own: Option<Place>,
}

/// A chat can briefly borrow its workspace's preview without opening the
/// underlying drawer, switching computers or changing the saved drawer tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HomePane {
    Wall,
    Split,
    Detail,
}

/// Settings borrows the drawer. Only explicit resource navigation replaces
/// the workspace's saved surface, even when Settings is opened repeatedly.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    Overview,
    Appearance,
    DirectAppearance,
}

struct SettingsVisit {
    machine: Option<super::sessions::Machine>,
    source: Surface,
    was_open: bool,
    page: SettingsPage,
}

impl SettingsVisit {
    fn back_target(&self) -> Option<Surface> {
        if self.page == SettingsPage::Appearance {
            Some(Surface::ComputerSettings)
        } else {
            self.was_open.then_some(self.source)
        }
    }
}

pub(super) struct RightSidebar {
    /// Borrowed handles to the window's first-class Agent and Context cores.
    bench: Entity<AgentBench>,
    context: ContextHandles,
    /// Single authoritative hosted-project slot shared with `ContextDrawer`
    /// and `FilesBrowser`.
    host: Entity<ActiveDrawerHost>,
    /// Dedicated outer shells rendered in the right column.
    files_shell: Entity<FilesRightShell>,
    context_drawer: Entity<ContextDrawer>,
    preferences: Entity<PreferencesStore>,
    panes: Entity<PaneLayout>,
    view: WorkspaceView,
    surface: Surface,
    /// Saved right-column state per outer view so toggling `Files` ↔ `Agent`
    /// restores each shell's own drawer state without cross-contaminating.
    files_right_open: bool,
    files_surface: Surface,
    agent_right_open: bool,
    agent_surface: Surface,
    navigation: navigation::DrawerNavigation,
    settings: Option<SettingsVisit>,
    /// Whether the window is currently showing Homepage.
    home_visible: bool,
    /// None: normal workspace drawer. Home never writes its pane preference.
    home_pane: Option<HomePane>,
    /// The column looks at a computer of its own (`sidebar_computers`).
    computers: Option<computers::Computers>,
    kept: computers::Kept,
    /// Last computer badge projected for the collapsed top-right trigger so
    /// `sessions`/`cloud_catalog` observers only notify when the badge changes.
    last_badge: Option<ActiveComputerBadge>,
    /// The stored surface has been applied (once, when preferences load).
    restored: bool,
    file_mode: bool,
}
impl EventEmitter<SidebarEvent> for RightSidebar {}

impl RightSidebar {
    pub(in crate::app) fn files_presentation(&self, cx: &App) -> Entity<FilesBrowser> {
        self.context_drawer.read(cx).files_browser().clone()
    }

    pub fn new(
        surface: Surface,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        bench: Entity<AgentBench>,
        context: ContextHandles,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_view = preferences.read(cx).state.workspace_view;
        let is_agent = initial_view == WorkspaceView::Agent;
        let initial_surface = if is_agent && surface == Surface::Agent {
            Surface::Files
        } else {
            surface
        };
        let host = cx.new(|_| ActiveDrawerHost::default());
        let files_shell = cx.new(|cx| {
            FilesRightShell::new(
                bench.clone(),
                context.source_control.clone(),
                context.cloud_history.clone(),
                context.computer_tools.clone(),
                if is_agent {
                    Surface::Agent
                } else {
                    initial_surface
                },
                cx,
            )
        });
        let context_drawer = cx.new(|cx| {
            ContextDrawer::new(
                context.clone(),
                preferences.clone(),
                panes.clone(),
                host.clone(),
                if is_agent {
                    initial_surface
                } else {
                    Surface::Files
                },
                cx,
            )
        });
        cx.subscribe(&context_drawer, |s, _, event, cx| match event {
            ContextDrawerEvent::AddPhone => cx.emit(SidebarEvent::AddPhone),
            ContextDrawerEvent::DevicesChanged => {
                s.settle_phone(cx);
                s.notify_if_badge_changed(cx);
                cx.notify();
            }
            ContextDrawerEvent::OpenFiles => s.open_files(cx),
            ContextDrawerEvent::BackToComputers => s.show_wall(cx),
            ContextDrawerEvent::ChooseRemoteFolder { device, at } => {
                cx.emit(SidebarEvent::ChooseRemoteFolder {
                    device: device.clone(),
                    at: *at,
                })
            }
            ContextDrawerEvent::ConnectChatApp { project } => {
                cx.emit(SidebarEvent::ConnectChatApp {
                    project: project.clone(),
                })
            }
            ContextDrawerEvent::OpenFile(path) => cx.emit(SidebarEvent::OpenFile(path.clone())),
            ContextDrawerEvent::OpenScreen | ContextDrawerEvent::ActivateScreen
                if s.home_detail() =>
            {
                cx.emit(SidebarEvent::FocusChatScreen);
            }
            ContextDrawerEvent::OpenScreen => s.open_screen(cx),
            // The side that shows the screen also shows how to turn it on.
            ContextDrawerEvent::ActivateScreen if s.computers.is_some() => s.reveal_screen(cx),
            ContextDrawerEvent::ActivateScreen => {
                s.reveal_screen(cx);
                s.context
                    .machine_screen
                    .update(cx, |screen, cx| screen.install_screen_now(cx));
            }
            ContextDrawerEvent::OpenHistory => s.open_changes_or_history(cx),
            ContextDrawerEvent::OpenComputerSettings => s.open_computer_settings(cx),
            ContextDrawerEvent::OpenAppearance => s.visit_settings(SettingsPage::Appearance, cx),
            ContextDrawerEvent::BackFromSettings => s.back_from_settings(cx),
            ContextDrawerEvent::OpenCloudComputerSettings => {
                cx.emit(SidebarEvent::OpenSettings(Page::CloudComputer))
            }
            ContextDrawerEvent::OpenPlanSettings => cx.emit(SidebarEvent::OpenSettings(Page::Plan)),
            ContextDrawerEvent::OpenProjectSettings => {
                cx.emit(SidebarEvent::OpenSettings(Page::Project))
            }
            ContextDrawerEvent::DeleteCloudComputer { management, name } => {
                cx.emit(SidebarEvent::DeleteCloudComputer {
                    management: management.clone(),
                    name: name.clone(),
                });
            }
            ContextDrawerEvent::Collapse => {
                s.collapse(cx);
                cx.emit(SidebarEvent::Closed);
            }
        })
        .detach();
        // History and Back store the surface (`rightSidebarSurface`).
        cx.subscribe(&context.source_control, |s, _, event, cx| match event {
            SourceControlEvent::OpenFile(path) => {
                cx.emit(SidebarEvent::OpenFile(PathBuf::from(path)))
            }
            SourceControlEvent::Surface => s.store(cx),
            SourceControlEvent::Failure => cx.emit(SidebarEvent::GitFailure),
        })
        .detach();
        // History's Close and Back leave the sidebar closed.
        cx.subscribe(&context.cloud_history, |s, _, event, cx| {
            let CloudHistoryEvent::Close = event;
            s.close_cloud_history(cx);
            cx.emit(SidebarEvent::Closed);
        })
        .detach();
        cx.observe(&context.source_control, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.computer_tools, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.machine_screen, |s, _, cx| {
            let fell_back = s.guard_screen_surface(cx);
            s.sync_screen_visibility(cx);
            if fell_back {
                s.sync_shells(cx);
                cx.notify();
            }
        })
        .detach();
        cx.observe(&panes, |s, _, cx| {
            s.reconcile_phone(cx);
            if s.panes.read(cx).right().open {
                s.context_drawer.update(cx, |d, cx| d.clear_collapsing(cx));
            } else if !s.home_detail() && s.surface == Surface::ComputerSettings {
                // Dragging the seam can close the pane without calling collapse().
                s.leave_settings(cx);
            }
            if !s.shows(Surface::Git, cx) {
                s.context
                    .source_control
                    .update(cx, |git, cx| git.cancel_panel_resize(cx));
            }
            s.sync_bench_visibility(cx);
            s.sync_screen_visibility(cx);
        })
        .detach();
        let this = cx.entity();
        cx.observe(&this, |s, _, cx| {
            s.sync_bench_visibility(cx);
            s.sync_screen_visibility(cx);
        })
        .detach();
        // The surface the closed sidebar opens on, once the stored one loads.
        cx.observe(&preferences, |s, preferences, cx| {
            let store = preferences.read(cx);
            if store.loaded {
                let surface = store.state.right_sidebar_surface;
                s.restore(surface, cx);
            }
            if s.guard_screen_surface(cx) {
                s.sync_shells(cx);
                s.sync_screen_visibility(cx);
                cx.notify();
            }
            s.guard_look(cx);
        })
        .detach();
        let initial_open = panes.read(cx).right().open;
        let mut sidebar = Self {
            bench,
            context,
            host,
            files_shell,
            context_drawer,
            preferences: preferences.clone(),
            panes,
            view: initial_view,
            surface: initial_surface,
            files_right_open: if is_agent { false } else { initial_open },
            files_surface: Surface::Agent,
            agent_right_open: if is_agent { initial_open } else { false },
            agent_surface: Surface::Files,
            navigation: Default::default(),
            // A capture can start directly in Settings, before Sessions attaches.
            settings: (initial_surface == Surface::ComputerSettings).then_some(SettingsVisit {
                machine: None,
                source: Surface::Files,
                was_open: false,
                page: SettingsPage::Overview,
            }),
            home_visible: false,
            home_pane: None,
            computers: None,
            kept: Default::default(),
            last_badge: None,
            restored: false,
            file_mode: false,
        };
        if preferences.read(cx).loaded && matches!(surface, Surface::Agent | Surface::Files) {
            let stored = preferences.read(cx).state.right_sidebar_surface;
            sidebar.restore(stored, cx);
        }
        sidebar.sync_shells(cx);
        sidebar.sync_bench_visibility(cx);
        sidebar
    }

    /// Connects the ADE `Sessions` store and `CloudCatalog` to the `Files`
    /// browser so its bottom path bar shares the exact same computer marks & names.
    pub fn set_sessions(
        &mut self,
        sessions: Entity<crate::app::sessions::Sessions>,
        cloud_catalog: Entity<crate::features::cloud::CloudCatalog>,
        cx: &mut Context<Self>,
    ) {
        if let Some(visit) = &mut self.settings {
            visit.machine = Some(sessions.read(cx).active_machine());
        }
        cx.observe(&sessions, |s, _, cx| {
            s.sync_destination(cx);
            s.notify_if_badge_changed(cx);
            // A peer and This Mac can both have no hosted workspace.
            if s.guard_screen_surface(cx) {
                s.sync_shells(cx);
                cx.notify();
            }
            s.sync_screen_visibility(cx);
        })
        .detach();
        cx.observe(&cloud_catalog, |s, _, cx| s.notify_if_badge_changed(cx))
            .detach();
        self.context_drawer
            .update(cx, |d, cx| d.set_sessions(sessions, cloud_catalog, cx));
        self.sync_destination(cx);
        self.last_badge = Some(self.active_computer_badge(None, false, cx));
    }

    fn notify_if_badge_changed(&mut self, cx: &mut Context<Self>) {
        let next = self.active_computer_badge(None, false, cx);
        if self.last_badge.as_ref() != Some(&next) {
            self.last_badge = Some(next);
            cx.notify();
        }
    }

    /// Whether the right column is currently showing the Agent-view Context
    /// Drawer rather than the Files-view right sidebar shell.
    pub(super) fn is_agent_shell(&self) -> bool {
        !self.file_mode && self.view == WorkspaceView::Agent
    }

    /// Hosted Cloud project currently shown by the Context Drawer, if any.
    pub fn hosted_project<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.host.read(cx).project.as_deref()
    }

    fn set_host(&self, next: Option<String>, cx: &mut App) -> bool {
        self.host.update(cx, |host, cx| {
            if host.project == next {
                return false;
            }
            host.project = next;
            cx.notify();
            true
        })
    }

    /// Active computer identity projected for the collapsed top-right trigger.
    pub(in crate::app) fn active_computer_badge(
        &self,
        hosted_override: Option<&str>,
        hosted_fallback: bool,
        cx: &App,
    ) -> ActiveComputerBadge {
        self.context_drawer
            .read(cx)
            .active_computer_badge(hosted_override, hosted_fallback, cx)
    }

    pub(in crate::app) fn has_local_phone(&self, cx: &App) -> bool {
        self.context_drawer.read(cx).has_phone(cx)
    }

    pub(in crate::app) fn supports_local_phone(&self, cx: &App) -> bool {
        self.context_drawer.read(cx).supports_local_phone(cx)
    }

    pub(in crate::app) fn open_phone(&mut self, cx: &mut Context<Self>) {
        if self.computers.is_some() {
            return self.look_at_phone(cx);
        }
        if self.context_drawer.read(cx).phone_offered(cx) {
            self.set_open(true, cx);
            self.context_drawer.update(cx, |d, cx| d.select_phone(cx));
        }
    }

    pub(in crate::app) fn reconcile_phone(&self, cx: &mut App) {
        self.context_drawer
            .update(cx, |d, cx| d.reconcile_phone(cx));
    }

    fn leave_phone(&self, cx: &mut App) {
        self.context_drawer
            .update(cx, |d, cx| d.leave_phone(false, cx));
    }

    /// The screen, pointer, flight animation and explorer share the same origin.
    pub(in crate::app) fn header_height(&self, cx: &App) -> f32 {
        let drawer = self.context_drawer.read(cx);
        let below =
            if self.computers.is_none() && drawer.two_rows(cx) && drawer.resources(cx).visible() {
                crate::theme::visuals::drawer().files.toolbar
            } else {
                0.
            };
        context_drawer::inspector_header_height() + below
    }

    fn sync_shells(&self, cx: &mut App) {
        let surface = self.surface;
        self.files_shell
            .update(cx, |shell, cx| shell.set_surface(surface, cx));
        self.context_drawer.update(cx, |drawer, cx| {
            let navigation = self
                .settings
                .as_ref()
                .map(|visit| (visit.page, visit.back_target()));
            drawer.set_surface(
                surface,
                self.is_agent_shell(),
                !self.home_visible && self.home_pane.is_none(),
                navigation,
                cx,
            );
            drawer.set_panel(self.computers_panel(), cx);
        });
    }

    fn screen_tab_available(&self, cx: &App) -> bool {
        self.context_drawer.read(cx).screen_tab_available(cx)
    }
    fn screen_live_available(&self, cx: &App) -> bool {
        self.screen_tab_available(cx) && self.context.machine_screen.read(cx).entry_available(cx)
    }
    pub fn viewing_screen(&self, cx: &App) -> bool {
        self.shows(Surface::Screen, cx)
    }

    /// Falls back from `Surface::Screen` to `Surface::Files` whenever the active
    /// computer has no Screen tab (e.g. a disabled Cloud Screen experiment).
    fn guard_screen_surface(&mut self, cx: &App) -> bool {
        // A look at another computer does not depend on the chat's own screen.
        if self.home_pane.is_some() || self.computers.is_some() || self.screen_tab_available(cx) {
            return false;
        }
        if self.agent_surface == Surface::Screen {
            self.agent_surface = Surface::Files;
        }
        if self.surface == Surface::Screen {
            self.surface = Surface::Files;
            return true;
        }
        false
    }

    fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        self.leave_phone(cx);
        self.settings = None;
        self.surface = surface;
        if self.is_agent_shell() && self.home_pane.is_none() {
            self.agent_surface = surface;
        }
        self.sync_shells(cx);
    }

    /// Switches right-column shell state between `Files` and `Agent` views,
    /// preserving each shell's open state and active tab independently.
    pub fn set_workspace_view(&mut self, view: WorkspaceView, cx: &mut Context<Self>) {
        if self.file_mode || self.view == view {
            return;
        }
        self.leave_settings(cx);
        let currently_open = self.open(cx);
        match self.view {
            WorkspaceView::Files => {
                self.files_right_open = currently_open;
                self.files_surface = match self.surface {
                    Surface::Files
                    | Surface::Preview
                    | Surface::Browser
                    | Surface::Screen
                    | Surface::ComputerSettings => Surface::Agent,
                    other => other,
                };
            }
            WorkspaceView::Agent => {
                self.agent_right_open = currently_open;
                self.agent_surface = match self.surface {
                    Surface::Agent | Surface::ComputerTools => Surface::Files,
                    other => other,
                };
                if self.context.machine_screen.read(cx).is_shown(cx) {
                    self.context.machine_screen.update(cx, |s, cx| s.close(cx));
                }
            }
        }
        self.view = view;
        if view == WorkspaceView::Agent {
            self.surface = match self.agent_surface {
                Surface::Agent | Surface::ComputerTools => Surface::Files,
                other => other,
            };
            self.sync_destination(cx);
            self.guard_screen_surface(cx);
            self.set_open(self.agent_right_open, cx);
        } else {
            self.surface = match self.files_surface {
                Surface::Files
                | Surface::Preview
                | Surface::Browser
                | Surface::Screen
                | Surface::ComputerSettings => Surface::Agent,
                other => other,
            };
            self.set_open(self.files_right_open, cx);
        }
        self.sync_shells(cx);
        self.sync_bench_visibility(cx);
        self.sync_screen_visibility(cx);
        cx.notify();
    }

    /// Updates Homepage visibility and active hosted Cloud project id.
    pub fn set_window_context(
        &mut self,
        home_visible: bool,
        hosted_project: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let host_changed = self.set_host(hosted_project, cx);
        let changed = self.home_visible != home_visible || host_changed;
        self.home_visible = home_visible;
        let fell_back = self.guard_screen_surface(cx);
        if changed || fell_back {
            self.sync_shells(cx);
            self.sync_bench_visibility(cx);
            self.sync_screen_visibility(cx);
            cx.notify();
        }
    }

    /// `AuxiliaryPanelHost`'s `contentVisible`: in `Files` view (and File Mode)
    /// `AgentBench` presents its items only while the open right sidebar shows
    /// it; in `Agent` view it lives on the main canvas and stays live whenever
    /// Homepage is hidden.
    pub(super) fn sync_bench_visibility(&self, cx: &mut App) {
        let visible = if self.is_agent_shell() {
            !self.home_visible && self.home_pane != Some(HomePane::Wall)
        } else {
            self.shows(Surface::Agent, cx)
        };
        self.bench.update(cx, |b, cx| {
            b.set_content_visible(visible, cx);
            if visible {
                b.ensure_open_tab(cx);
            }
        });
    }

    /// Hands `MachineScreen` lifecycle ownership to All computers while it is
    /// open and reconciles the active computer's screen as soon as it closes.
    pub fn set_overview(&mut self, open: bool, chat: bool, cx: &mut Context<Self>) {
        let previous = self.home_pane;
        if !open || !chat {
            self.close_home_detail(cx);
        } else if self.home_detail() {
            return;
        }
        if previous.is_none() && open {
            self.leave_phone(cx);
            self.leave_settings(cx);
            self.agent_surface = self.surface;
        }
        self.home_pane = open.then_some(if chat {
            HomePane::Split
        } else {
            HomePane::Wall
        });
        if previous != self.home_pane {
            self.sync_shells(cx);
            self.sync_bench_visibility(cx);
            cx.notify();
        }
        if previous.is_some() == open {
            return;
        }
        // The template is owned by ContextDrawer. Home borrows only the monitor.
        if self.computers.is_none() {
            self.context
                .machine_screen
                .update(cx, |s, cx| s.present_in_home(open, cx));
        }
        if !open {
            self.sync_destination(cx);
            let fell_back = self.guard_screen_surface(cx);
            self.sync_shells(cx);
            // The existing sidebar observer reconciles visibility after the
            // navigation event has selected its final machine and tab.
            if fell_back {
                cx.notify();
            }
        }
    }

    /// Keeps the shared `MachineScreen` visibility aligned with the ADE View's
    /// `Screen` resource tab (no-op in IDE View where Header owns the screen).
    fn sync_screen_visibility(&self, cx: &mut App) {
        // The window binds the screen of the computer in view, not the chat's.
        if !self.is_agent_shell() || self.home_pane.is_some() || self.computers.is_some() {
            return;
        }
        let remote = self.context_drawer.read(cx).remote_device(cx);
        let personal = remote.is_some();
        let project = self.host.read(cx).project.clone();
        self.context.machine_screen.update(cx, |s, cx| {
            s.bind_personal(remote, cx);
            // The old file workspace can outlive its chat for a few events.
            // Never offer its screen under the incoming project's header.
            if !personal
                && let Some(po_client::application::computers::ConnectionTarget::Cloud(bound)) =
                    s.bound_machine()
                && project.as_ref().is_some_and(|id| id != &bound)
            {
                s.set_target(None, cx);
            }
        });
        let connecting_cloud = !personal
            && !self.home_visible
            && self.shows(Surface::Screen, cx)
            && self.screen_tab_available(cx)
            && !self.context.machine_screen.read(cx).has_target();
        let pending = project.filter(|_| connecting_cloud);
        self.context
            .machine_screen
            .update(cx, |s, cx| s.set_pending_cloud_project(pending, cx));
        let wants_screen = !self.home_visible
            && self.shows(Surface::Screen, cx)
            && (self.screen_live_available(cx) || connecting_cloud);
        let screen = self.context.machine_screen.read(cx);
        if wants_screen {
            if !screen.is_shown(cx) {
                self.context.machine_screen.update(cx, |s, cx| s.show(cx));
            }
        } else if screen.is_shown(cx) {
            self.context.machine_screen.update(cx, |s, cx| s.close(cx));
        }
    }

    /// Unified background ground for the right column so the Agent-view Context
    /// Drawer header blends seamlessly with its active surface below.
    pub(in crate::app) fn surface_bg(&self, cx: &App) -> Rgba {
        if self.is_agent_shell() {
            self.context_drawer.read(cx).surface_bg(cx)
        } else {
            cx.palette().auxiliary()
        }
    }

    pub(super) fn open(&self, cx: &App) -> bool {
        // Stored drawer preferences are not evidence that a compute surface is visible.
        self.home_detail() || (self.home_pane.is_none() && self.panes.read(cx).right().open)
    }

    pub(super) fn home_detail(&self) -> bool {
        self.home_pane == Some(HomePane::Detail)
    }

    pub(super) fn close_home_detail(&mut self, cx: &mut Context<Self>) {
        if self.home_detail() {
            self.home_pane = Some(HomePane::Split);
            self.surface = self.agent_surface;
            self.sync_shells(cx);
            cx.notify();
        }
    }

    /// Whether the ADE right drawer is currently open on a surface that
    /// requires a live Cloud sandbox/workspace (`Files`, `Preview`, `Screen`,
    /// or `CloudHistory`).
    pub(super) fn needs_cloud_compute(&self, cx: &App) -> bool {
        self.is_agent_shell()
            && !self.context_drawer.read(cx).showing_phone()
            // Looking never wakes a computer; its own button does.
            && !(self.computers.is_some() && self.surface == Surface::Screen)
            && po_client::application::account::wake_policy::surface_needs_compute(
                self.open(cx),
                self.surface.compute_surface(),
            )
    }

    pub(super) fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if !open {
            self.leave_phone(cx);
            self.leave_settings(cx);
            self.set_wide(false, cx);
        }
        if !open || self.surface != Surface::Git {
            self.context
                .source_control
                .update(cx, |git, cx| git.cancel_panel_resize(cx));
        }
        if let Some(pane) = self.home_pane {
            if open && pane != HomePane::Wall && self.surface != Surface::Screen {
                self.context.machine_screen.update(cx, |s, cx| {
                    s.release_control(cx);
                    s.set_expanded(false, cx);
                });
                self.context_drawer
                    .update(cx, |d, cx| d.clear_collapsing(cx));
                self.home_pane = Some(HomePane::Detail);
                cx.notify();
            } else {
                self.close_home_detail(cx);
            }
            return;
        }
        self.panes.update(cx, |p, cx| p.set_right_open(open, cx));
        self.settle_place(cx);
    }

    /// The sidebar, open or not, shows `surface`.
    #[cfg(test)]
    pub fn is(&self, surface: Surface) -> bool {
        self.surface == surface
    }

    #[cfg(test)]
    pub(in crate::app) fn files_browser_metrics(&self, cx: &App) -> (usize, usize, usize, usize) {
        self.context_drawer
            .read(cx)
            .files_browser()
            .read(cx)
            .test_metrics()
    }

    #[cfg(test)]
    pub(in crate::app) fn scroll_files_grid_to(&self, row: usize, cx: &mut App) {
        let fb = self.context_drawer.read(cx).files_browser().clone();
        fb.update(cx, |fb, cx| {
            fb.test_scroll_grid_to(row);
            cx.notify();
        });
    }

    #[cfg(test)]
    pub(in crate::app) fn scroll_files_list_to(&self, row: usize, cx: &mut App) {
        let fb = self.context_drawer.read(cx).files_browser().clone();
        fb.update(cx, |fb, cx| {
            fb.test_scroll_list_to(row);
            cx.notify();
        });
    }

    /// The sidebar is open on `surface`.
    pub fn shows(&self, surface: Surface, cx: &App) -> bool {
        self.open(cx) && self.surface == surface && !self.context_drawer.read(cx).showing_phone()
    }

    /// Updates right-column metadata when a local or hosted workspace is entered.
    pub fn enter(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        self.set_host(hosted_project, cx);
        self.sync_destination(cx);
        self.guard_screen_surface(cx);
        self.sync_shells(cx);
        self.sync_bench_visibility(cx);
        self.sync_screen_visibility(cx);
        cx.notify();
    }

    /// Frame-0 atomic context update when ADE View switches to another Machine:
    /// updates `host` immediately so the right drawer's path bar and
    /// Files skeleton reflect the target Machine, and exits any stale file
    /// `Preview` (or `Screen` when leaving a screen-capable Cloud Computer) back
    /// to `Surface::Files`.
    pub fn begin_context_switch(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        if !self.is_agent_shell() {
            return;
        }
        self.set_host(hosted_project, cx);
        self.sync_destination(cx);
        self.guard_screen_surface(cx);
        self.sync_shells(cx);
        self.sync_screen_visibility(cx);
        cx.notify();
    }

    /// Configures the right column for an HTML File Mode window (Agent surface only).
    pub fn enter_file_mode(&mut self, cx: &mut Context<Self>) {
        self.context
            .source_control
            .update(cx, |git, cx| git.cancel_panel_resize(cx));
        self.settings = None;
        self.file_mode = true;
        self.restored = true;
        self.surface = Surface::Agent;
        self.sync_shells(cx);
        self.sync_bench_visibility(cx);
        cx.notify();
    }

    /// Ensures the `Files` view right sidebar reveals `AgentBench` (no-op in
    /// `Agent` view where `AgentBench` is already on the main canvas).
    pub fn reveal_agent_in_files_view(&mut self, cx: &mut Context<Self>) {
        if !self.is_agent_shell() {
            self.surface = Surface::Agent;
            self.sync_shells(cx);
            self.store(cx);
            self.set_open(true, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------- Context Drawer tabs

    /// Opens the Agent-view right Context Drawer on Files (`Explorer`).
    pub fn open_files(&mut self, cx: &mut Context<Self>) {
        self.remember_resource(Surface::Files, cx);
        self.set_surface(Surface::Files, cx);
        self.set_open(true, cx);
        if self.is_agent_shell() && self.context_drawer.read(cx).remote_device(cx).is_none() {
            cx.emit(SidebarEvent::ComputeSurfaceOpened);
        }
        cx.notify();
    }

    /// Toggles the Agent-view right Context Drawer's Files tab.
    pub fn toggle_files(&mut self, cx: &mut Context<Self>) {
        if self.shows(Surface::Files, cx) {
            return self.set_open(false, cx);
        }
        self.open_files(cx);
    }

    /// Opens the Agent-view right Context Drawer on Preview (`EditorArea`),
    /// nested inside the `Files` resource tab.
    pub fn open_preview(&mut self, cx: &mut Context<Self>) {
        self.remember_resource(Surface::Preview, cx);
        self.set_surface(Surface::Preview, cx);
        self.set_open(true, cx);
        if self.is_agent_shell() && self.context_drawer.read(cx).remote_device(cx).is_none() {
            cx.emit(SidebarEvent::ComputeSurfaceOpened);
        }
        cx.notify();
    }

    /// Opens an `http://` or `https://` URL inside the ADE View right Context
    /// Drawer's embedded Browser surface (`Surface::Browser`).
    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.context_drawer.update(cx, |d, cx| d.open_url(url, cx));
        self.set_surface(Surface::Browser, cx);
        self.set_open(true, cx);
        cx.notify();
    }

    /// Toggles the Agent-view right Context Drawer's Preview view.
    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        if self.open(cx) && self.surface == Surface::Preview {
            return self.set_open(false, cx);
        }
        self.open_preview(cx);
    }

    /// Open a remote screen or its activation prompt. This Mac opens Files.
    pub fn open_screen(&mut self, cx: &mut Context<Self>) {
        self.reveal_screen(cx);
        if self.computers.is_none()
            && self.shows(Surface::Screen, cx)
            && self.screen_tab_available(cx)
        {
            self.context
                .machine_screen
                .update(cx, |s, cx| s.request_screen_access(cx));
        }
    }

    pub(in crate::app) fn reveal_screen(&mut self, cx: &mut Context<Self>) {
        if self.computers.is_some() {
            return self.look_at(self.own_machine(cx), cx);
        }
        if !self.screen_tab_available(cx) {
            return self.open_files(cx);
        }
        self.remember_resource(Surface::Screen, cx);
        self.set_surface(Surface::Screen, cx);
        self.set_open(true, cx);
        self.sync_screen_visibility(cx);
        if self.is_agent_shell() && self.hosted_project(cx).is_some() {
            cx.emit(SidebarEvent::ComputeSurfaceOpened);
        }
        cx.notify();
    }

    pub fn open_computer_settings(&mut self, cx: &mut Context<Self>) {
        self.visit_settings(SettingsPage::Overview, cx);
    }

    /// A resource from the previous machine is never a valid return target.
    pub(in crate::app) fn open_switched_computer_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_destination(cx);
        self.open_computer_settings(cx);
    }

    pub fn open_computer_appearance(&mut self, cx: &mut Context<Self>) {
        self.visit_settings(SettingsPage::DirectAppearance, cx);
    }

    fn visit_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        let machine = self.context_drawer.read(cx).active_machine(cx);
        if let Some(visit) = &mut self.settings
            && visit.machine == machine
        {
            visit.page = page;
        } else {
            self.settings = Some(SettingsVisit {
                machine,
                source: match self.surface {
                    Surface::ComputerSettings | Surface::Agent | Surface::ComputerTools => {
                        Surface::Files
                    }
                    other => other,
                },
                was_open: self.open(cx),
                page,
            });
        }
        self.surface = Surface::ComputerSettings;
        self.sync_shells(cx);
        self.set_open(true, cx);
        cx.notify();
    }

    /// Restore the underlying resource without activating it on collapse.
    fn leave_settings(&mut self, cx: &mut Context<Self>) {
        let Some(visit) = self.settings.take() else {
            return;
        };
        let surface = match visit.source {
            _ if visit.machine != self.context_drawer.read(cx).active_machine(cx) => Surface::Files,
            Surface::Screen if !self.screen_tab_available(cx) => Surface::Files,
            Surface::Preview if self.context_drawer.read(cx).preview_path(cx).is_none() => {
                Surface::Files
            }
            Surface::CloudHistory
                if !self
                    .context
                    .cloud_history
                    .read(cx)
                    .matches(self.hosted_project(cx), cx) =>
            {
                Surface::Files
            }
            other => other,
        };
        self.set_surface(surface, cx);
        cx.notify();
    }

    pub(in crate::app) fn back_from_settings(&mut self, cx: &mut Context<Self>) {
        let Some(visit) = &self.settings else { return };
        match visit.back_target() {
            Some(Surface::ComputerSettings) => self.open_computer_settings(cx),
            None => {
                self.collapse(cx);
                cx.emit(SidebarEvent::Closed);
            }
            Some(_) => {
                self.leave_settings(cx);
                if self.needs_cloud_compute(cx)
                    && self.context_drawer.read(cx).remote_device(cx).is_none()
                {
                    cx.emit(SidebarEvent::ComputeSurfaceOpened);
                }
            }
        }
    }

    /// Drawer Changes/History tab: switches to CloudHistory (hosted) or Git (local).
    fn open_changes_or_history(&mut self, cx: &mut Context<Self>) {
        if let Some(project) = self.host.read(cx).project.clone() {
            self.set_surface(Surface::CloudHistory, cx);
            let open = self
                .context
                .cloud_history
                .update(cx, |h, cx| h.open(&project, cx));
            self.set_open(open, cx);
            if open && self.is_agent_shell() {
                cx.emit(SidebarEvent::ComputeSurfaceOpened);
            }
        } else {
            self.set_surface(Surface::Git, cx);
            self.context.source_control.update(cx, |s, cx| {
                s.show_changes(cx);
                s.refresh(cx);
            });
            self.store(cx);
            self.set_open(true, cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------- Header entries

    /// ⌘J (`ToggleRightSidebar`):
    /// - In `Files` view (or File Mode): close `AgentBench` when it shows, else reveal it.
    /// - In `Agent` view: resume previews, the browser or computer settings;
    ///   otherwise start on Files here and Screen on other computers.
    pub fn toggle_agent(&mut self, cx: &mut Context<Self>) {
        if self.is_agent_shell() {
            if self.open(cx) {
                return self.set_open(false, cx);
            }
            return self.reopen_drawer(cx);
        }
        if self.open(cx) && self.surface == Surface::Agent {
            return self.set_open(false, cx);
        }
        self.surface = Surface::Agent;
        self.sync_shells(cx);
        self.store(cx);
        self.set_open(true, cx);
        self.bench.update(cx, |b, cx| {
            b.set_content_visible(true, cx);
            b.ensure_open_tab(cx);
        });
        cx.notify();
    }

    /// Focuses the active `AgentBench` chat or launcher composer when visible
    /// in the right sidebar (`Files` view / File Mode).
    pub fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_agent_shell() && self.shows(Surface::Agent, cx) {
            self.bench.update(cx, |b, cx| b.focus_active(window, cx));
        }
    }

    /// The Changes entry (`useGitPresentation.toggle`): close Git when it
    /// shows (Changes or History), else reveal the Changes list.
    pub fn toggle_git(&mut self, cx: &mut Context<Self>) {
        if self.open(cx) && self.surface == Surface::Git {
            return self.set_open(false, cx);
        }
        self.set_surface(Surface::Git, cx);
        self.context.source_control.update(cx, |s, cx| {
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
            self.context.cloud_history.update(cx, |h, cx| h.close(cx));
            false
        } else {
            self.set_surface(Surface::CloudHistory, cx);
            self.context
                .cloud_history
                .update(cx, |h, cx| h.open(project, cx))
        };
        self.set_open(open, cx);
        cx.notify();
        open
    }

    /// A tool of the other computer's folder: close it when it shows, else
    /// show it (`DeviceFolderHeaderActions`).
    pub fn toggle_computer_tool(
        &mut self,
        tool: crate::features::computers::Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shows_computer_tool(tool, cx) {
            return self.set_open(false, cx);
        }
        let shown = self
            .context
            .computer_tools
            .update(cx, |h, cx| h.show(tool, window, cx));
        if shown {
            self.settings = None;
            self.surface = Surface::ComputerTools;
            self.sync_shells(cx);
            self.set_open(true, cx);
        }
        cx.notify();
    }

    pub fn shows_computer_tool(&self, tool: crate::features::computers::Tool, cx: &App) -> bool {
        self.shows(Surface::ComputerTools, cx)
            && self.context.computer_tools.read(cx).tool == Some(tool)
    }

    /// The other computer's folder left: its tools close with it.
    pub fn leave_computer_tools(&mut self, cx: &mut Context<Self>) {
        if self.surface == Surface::ComputerTools {
            self.set_open(false, cx);
            self.surface = if self.is_agent_shell() {
                Surface::Files
            } else {
                Surface::Agent
            };
            self.sync_shells(cx);
        }
    }

    /// History closed itself (Close, Back): the sidebar closes on it and
    /// its reads go.
    pub fn close_cloud_history(&mut self, cx: &mut Context<Self>) {
        if self.surface == Surface::CloudHistory {
            self.set_open(false, cx);
        }
        self.context.cloud_history.update(cx, |h, cx| h.close(cx));
    }

    /// `closeWorkspaceSidebars`: the sidebar collapses; drafts, widths and
    /// sessions stay.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        self.leave_settings(cx);
        if self.surface == Surface::CloudHistory {
            self.context.cloud_history.update(cx, |h, cx| h.close(cx));
        }
        self.set_open(false, cx);
    }

    /// The keyboard, computer button and edge gesture reopen the same resource.
    fn reopen_drawer(&mut self, cx: &mut Context<Self>) {
        // The first time it opens at the chat's computer. After that it opens
        // on what it showed last.
        if self.computers.is_some()
            && (self.surface == Surface::Screen || self.host.read(cx).own.is_none())
        {
            return self.open_computers(cx);
        }
        match self.surface {
            Surface::Files | Surface::Preview | Surface::Browser => {}
            Surface::Screen => return self.open_screen(cx),
            _ => return self.open_files(cx),
        }
        self.set_open(true, cx);
        if self.needs_cloud_compute(cx) {
            cx.emit(SidebarEvent::ComputeSurfaceOpened);
        }
        cx.notify();
    }

    pub fn pulled_out(&mut self, cx: &mut Context<Self>) {
        if self.is_agent_shell() {
            return self.reopen_drawer(cx);
        }
        if matches!(
            self.surface,
            Surface::CloudHistory
                | Surface::ComputerTools
                | Surface::Files
                | Surface::Preview
                | Surface::Browser
                | Surface::Screen
                | Surface::ComputerSettings
        ) {
            self.surface = Surface::Agent;
        }
        self.sync_shells(cx);
    }

    /// `useCloudWorkspaceSidebar`: History lives only in the scope it opened
    /// in (Project, account, session generation, API) and only while the
    /// sidebar is open; out of it, it closes (its reads are gone).
    pub fn guard_cloud_history(&mut self, project: Option<&str>, cx: &mut Context<Self>) {
        let open = self.open(cx);
        if self.surface != Surface::CloudHistory
            || !(open || self.context.cloud_history.read(cx).is_open())
        {
            return;
        }
        if open && self.context.cloud_history.read(cx).matches(project, cx) {
            return;
        }
        self.context.cloud_history.update(cx, |h, cx| h.close(cx));
        self.set_open(false, cx);
    }

    // ------------------------------------------------------- stored surface

    /// `rightSidebarSurface` as stored: History while Changes shows it. A
    /// hosted Project's History is not a stored surface.
    pub fn stored(&self, cx: &App) -> Option<RightSidebarSurface> {
        match self.surface {
            Surface::Agent | Surface::Files | Surface::Preview | Surface::Browser => {
                Some(RightSidebarSurface::Chat)
            }
            Surface::Git if self.context.source_control.read(cx).history_open() => {
                Some(RightSidebarSurface::History)
            }
            Surface::Git => Some(RightSidebarSurface::Changes),
            Surface::Screen
            | Surface::CloudHistory
            | Surface::ComputerSettings
            | Surface::ComputerTools => None,
        }
    }

    /// Store the surface (`setRightSidebarSurface`, IDE View only).
    pub fn store(&self, cx: &mut App) {
        if self.file_mode || self.is_agent_shell() {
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
    /// writes. In ADE View, the stored IDE surface stays on `files_surface`
    /// while the Context Drawer keeps `Files` as its default surface.
    pub(super) fn restore(&mut self, stored: RightSidebarSurface, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.restored, true) || self.open(cx) {
            return;
        }
        let ide_surface = match stored {
            RightSidebarSurface::Chat => Surface::Agent,
            RightSidebarSurface::Changes | RightSidebarSurface::History => Surface::Git,
        };
        self.files_surface = ide_surface;
        if !self.is_agent_shell() {
            self.surface = ide_surface;
        }
        let history = stored == RightSidebarSurface::History;
        self.context
            .source_control
            .update(cx, |s, cx| s.restore_history(history, cx));
        self.sync_shells(cx);
        cx.notify();
    }
}

impl Render for RightSidebar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.is_agent_shell() {
            self.context_drawer.clone().into_any_element()
        } else {
            self.files_shell.clone().into_any_element()
        }
    }
}
