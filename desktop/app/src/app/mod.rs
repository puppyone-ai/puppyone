use crate::{
    documents::Intent,
    file_bench::workbench::runtime::Runtime as Documents,
    features::settings::WorkspaceView,
    geometry::Rect,
    theme::{self, Theme},
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};
use std::path::PathBuf;
mod active_context;
mod ade_intro;
pub(crate) mod agent_bench;
mod agent_sidebar;
mod appearance;
mod audience;
pub(crate) mod background;
mod chrome;
mod dev;
pub use chrome::Popover;
mod cloud_agents_ui;
mod cloud_authority;
mod cloud_computer_ui;
mod cloud_members_ui;
pub(crate) mod coachmarks;
mod command;
mod computer_guide;
mod context;
mod create_machine;
mod dialogs;
mod editor_area;
mod editor_start;
mod editor_workbench;
mod explorer;
mod transfer;
mod file_mode;
mod file_sheet;
mod header;
mod home;
mod computer_sharing;
mod machine_place;
pub(crate) mod menus;
mod overview;
mod panes;
mod project;
mod project_actions;
pub(crate) mod right_sidebar;
mod session;
mod sessions;
mod sidebar;
mod space_swipe;
mod template_view;
mod user_account;
mod views;
mod window_cloud;
mod window_sync;
pub mod windows;
use command::on_shell_actions;
pub use command::{Command, on_global_shell_actions};
use dialogs::{DialogEvent, DialogKey, DialogLayer, Modal, Task};
#[cfg(feature = "dev-capture")]
pub(crate) use dialogs::{settings_dialog, task_backdrop};
use explorer::{Explorer, ExplorerEvent, ExplorerSession, Host, SessionEvent};
pub use menus::{app_menus, bind_keys, dock_menu, on_app_actions};
use panes::{Layout, PaneEvent, PaneLayout, Side};
use right_sidebar::Surface;
use sidebar::SidebarFooter;
/// Cached pane views fill their frame and rerender only when notified.
pub(super) fn fill() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

pub struct Shell {
    /// First-class Context core: documents runtime, project lifecycle, owner key and applied title.
    session: session::WindowSession,
    /// Shared preferences and what the window projects of them.
    prefs: appearance::WindowPreferences,
    /// Explorer and right sidebar frames: open, width, edge drags and motion.
    panes: Entity<PaneLayout>,
    /// First-class Agent core: `AgentBench`, launcher, `Sessions` store, and Agent left sidebar.
    agent: agent_bench::AgentCore,
    /// First-class Context core: per-project Explorer session and view.
    explorer: explorer::ExplorerPane,
    transfers: Entity<transfer::Transfers>,
    /// First-class Context core: editor area (main canvas in Files view, Context Drawer Preview in Agent view).
    editor: Entity<editor_area::EditorArea>,
    /// First-class Context core auxiliaries: Git source control, Cloud history, and remote computer tools.
    context: context::ContextTools,
    /// Outer right-column coordinator rendering `FilesRightShell` (Files view) or `ContextDrawer` (Agent view).
    sidebar: Entity<right_sidebar::RightSidebar>,
    /// The Header, its popovers, the project rail and the introductions.
    chrome: Entity<chrome::WindowChrome>,
    home: Entity<home::Homepage>,
    intro: ade_intro::Intro,
    /// The window's Cloud: catalog, association, publication, Agents, Share.
    cloud: Entity<window_cloud::WindowCloud>,
    /// Window dialogs, bottom to top, and the Settings and Help content.
    dialogs: Entity<DialogLayer>,
    /// A file window's own state (File Mode); `None` for a project window.
    pub(super) file: Option<Entity<file_mode::FileWindow>>,
    /// Last outer shell view applied across Context and Agent cores.
    applied_view: WorkspaceView,
    /// The window's own focus and where everything sat last frame.
    frame: WindowFrame,
}
/// The window as a frame: its own focus, where everything sits this frame
/// (pane motion included), and the capture taken of it.
struct WindowFrame {
    /// Only reposition native window buttons when the active title row changes.
    title_row_height: f32,
    focus: FocusHandle,
    layout: Layout,
    captured: bool,
    #[cfg(feature = "dev-capture")]
    capture_scenario: Option<dev::capture_scenario::CaptureScenario>,
    #[cfg(test)]
    frames: usize,
}
fn at(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
}
impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fixture = cfg!(test)
            || std::env::var_os("PUPPYONE_FIXTURE").is_some()
            || std::env::var_os("PUPPYONE_SCREENSHOT").is_some();
        let launch = windows::take_launch(cx);
        let preferences = windows::shared_preferences(fixture, cx);
        let plan = launch.plan(fixture);
        Self::build(fixture, preferences, plan, window, cx)
    }
    fn build(
        fixture: bool,
        preferences: Entity<crate::features::settings::PreferencesStore>,
        plan: windows::LaunchPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        crate::platform::window::apply_window_icon(window);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |s, cx| s.should_close(window, cx))
                .unwrap_or(true)
        });
        crate::features::cloud::account::observe(window, cx, Self::account_changed).detach();
        let directory = crate::features::computers::global(cx);
        cx.observe_in(&directory, window, |s, _, window, cx| {
            s.guard_device_binding(window, cx);
            s.restore_device(window, cx);
            s.sync_computer_tools(cx);
        })
        .detach();
        let feed = crate::features::computers::server_status_feed(cx);
        cx.observe_in(&feed, window, |s, _, window, cx| {
            s.guard_device_binding(window, cx);
        })
        .detach();
        let explorer_session = cx.new(|cx| ExplorerSession::new(fixture, preferences.clone(), cx));
        let key = crate::features::agent_presence::owner(window);
        let docs = cx.new(|cx| session::DocumentSession::new(fixture, key.clone(), cx));
        let editor = cx.new(|cx| {
            editor_area::EditorArea::new(
                docs.clone(),
                explorer_session.clone(),
                preferences.clone(),
                focus.clone(),
                key.clone(),
                window,
                cx,
            )
        });
        let dialogs = cx.new(|cx| DialogLayer::new(preferences.clone(), key.clone(), window, cx));
        let catalog = crate::features::cloud::global_catalog(cx);
        let panes = {
            let right = std::env::var("PUPPYONE_RIGHT").as_deref() == Ok("1");
            cx.new(|cx| PaneLayout::new(right, window, cx))
        };
        let project_actions = cx.new(|cx| {
            project_actions::ProjectActions::new(
                preferences.clone(),
                catalog.clone(),
                &dialogs,
                focus.clone(),
                cx,
            )
        });
        let home = cx.new(|cx| {
            home::Homepage::new(
                preferences.clone(),
                catalog.clone(),
                project_actions.clone(),
                &dialogs,
                focus.clone(),
                window,
                cx,
            )
        });
        let project =
            cx.new(|_| project::ProjectLifecycle::new(docs.clone(), preferences.clone(), fixture));
        let explorer_view = cx.new(|cx| {
            Explorer::new(explorer_session.clone(), preferences.clone(), cx)
                .with_presence_owner(key.clone())
        });
        let initial_view = preferences.read(cx).state.workspace_view;
        let is_agent = initial_view == WorkspaceView::Agent;
        explorer_view.update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        editor.update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        let context = context::ContextTools::new(window, cx);
        let agent = agent_bench::AgentCore::new(&preferences, catalog.clone(), &dialogs, initial_view, window, cx);
        let cloud = cx.new(|cx| {
            window_cloud::WindowCloud::new(
                preferences.clone(),
                catalog,
                context.source_control.clone(),
                &dialogs,
                focus.clone(),
                window,
                cx,
            )
        });
        let cloud_presence = cloud.read(cx).presence.clone();
        agent
            .launcher
            .update(cx, |l, cx| l.set_cloud_presence(cloud_presence, cx));
        let context_handles = context.handles(explorer_view.clone(), editor.clone(), docs.clone(), cloud.read(cx).screen.clone());
        let sidebar = cx.new(|cx| {
            right_sidebar::RightSidebar::new(
                right_sidebar::Surface::from_capture_env(),
                preferences.clone(),
                panes.clone(),
                agent.bench.clone(),
                context_handles,
                cx,
            )
        });
        agent
            .sidebar
            .update(cx, |left, cx| left.observe_devices(&sidebar, cx));
        let sidebar_catalog = cloud.read(cx).catalog.clone();
        agent
            .sessions
            .update(cx, |s, cx| s.observe_remote_open(&explorer_session, cx));
        sidebar.update(cx, |sb, cx| {
            sb.set_sessions(agent.sessions.clone(), sidebar_catalog, cx)
        });
        let coachmarks = cx.new(|cx| {
            coachmarks::HeaderCoachmarks::new(preferences.clone(), sidebar.clone(), context.source_control.clone(), dialogs.clone(), window, cx)
        });
        let chrome = cx.new(|cx| {
            chrome::WindowChrome::new(
                chrome::Owners {
                    preferences: preferences.clone(),
                    docs: docs.clone(),
                    project: project.clone(),
                    panes: panes.clone(),
                    sidebar: sidebar.clone(),
                    source_control: context.source_control.clone(),
                    computer_tools: context.computer_tools.clone(),
                    home: home.clone(),
                    cloud: cloud.clone(),
                    editor: editor.clone(),
                },
                project_actions.clone(),
                coachmarks.clone(),
                cx,
            )
        });
        cx.subscribe_in(&project_actions, window, |s, _, event, w, cx| {
            s.project_actions_event(event, w, cx)
        })
        .detach();
        cx.subscribe_in(&coachmarks, window, |s, _, event, w, cx| {
            let coachmarks::Introduce(command) = event;
            s.command(*command, w, cx)
        })
        .detach();
        let mut s = Self {
            transfers: transfer::Transfers::attach(&explorer_session, &docs, &agent.sidebar, &sidebar, cx),
            session: session::WindowSession::new(docs, project, key.clone()),
            agent,
            explorer: explorer::ExplorerPane {
                view: explorer_view,
                session: explorer_session,
            },
            context,
            prefs: appearance::WindowPreferences::new(preferences),
            panes,
            editor,
            sidebar,
            chrome,
            home,
            cloud,
            dialogs,
            file: None,
            applied_view: initial_view,
            intro: ade_intro::Intro::for_launch(plan.restore_last),
            frame: WindowFrame::new(focus),
        };
        s.wire(&s.session.docs.clone(), Self::woke, window, cx);
        s.wire(&s.session.project.clone(), Self::project_event, window, cx);
        s.wire(&s.editor.clone(), Self::editor_event, window, cx);
        s.wire(&s.home.clone(), Self::home_event, window, cx);
        s.wire(&s.chrome.clone(), Self::chrome_event, window, cx);
        s.wire(&s.dialogs.clone(), Self::dialog_event, window, cx);
        s.wire(&s.sidebar.clone(), Self::sidebar_event, window, cx);
        s.wire_agent_events(window, cx);
        s.wire(&s.cloud.clone(), Self::cloud_event, window, cx);
        s.wire(&s.panes.clone(), Self::pane_event, window, cx);
        s.wire(&s.explorer.session.clone(), Self::explorer_session_event, window, cx);
        s.wire(&s.explorer.view.clone(), Self::explorer_event, window, cx);
        s.wire(&s.transfers, |s, err, _, cx| s.show_error(err.0, cx), window, cx);
        s.wire(&s.prefs.store.clone(), Self::preferences_event, window, cx);
        s.wire_core_preferences(cx);
        cx.observe_in(&s.editor, window, |s, _, w, cx| s.sync_window_title(w, cx))
            .detach();
        cx.observe_in(&s.sidebar, window, |s, _, w, cx| s.gate_editors(w, cx)).detach();
        let bench = s.agent.bench.clone();
        views::install_agent_bench_top_chrome(&bench, &s.chrome, &s.agent.bench_top_state, is_agent, cx);
        cx.observe_in(&bench, window, |s, bench, w, cx| {
            background::tasks_changed(cx);
            s.gate_editors(w, cx);
            if s.is_agent_view(cx) {
                let has_header = bench.read(cx).has_top_header();
                if s.agent.bench_has_header != has_header {
                    s.agent.bench_has_header = has_header;
                    cx.notify();
                }
            }
        })
        .detach();
        // Value-gated DAG: Sessions -> RightSidebar (badge diff) -> WindowChrome (badge diff) -> AgentBench.
        cx.observe(&s.chrome, |s, _, cx| {
            // The app update notice stays in Row 1 even with both drawers
            // open. Invalidate whoever owns that row, including cached panes.
            if s.is_agent_view(cx) && s.prefs.store.read(cx).state.experimental.hidden_header {
                if s.agent.bench_has_header {
                    s.agent.bench.update(cx, |_, cx| cx.notify());
                } else {
                    cx.notify();
                }
            }
        })
        .detach();
        s.wire_editor_start(cx);
        cx.observe(&s.dialogs, |s, _, cx| {
            s.session.docs.read(cx).wake().notify()
        })
        .detach();
        cx.observe(&s.prefs.store, |s, _, cx| {
            s.session.docs.read(cx).wake().notify()
        })
        .detach();
        cx.observe_window_appearance(window, |s, w, cx| s.apply_appearance(w, cx))
            .detach();
        cx.observe(&s.agent.sessions, |s, _, cx| {
            if s.agent.live_enabled() || s.agent.sessions.read(cx).context().machine().is_remote() {
                cx.notify();
            }
        })
        .detach();
        let styles = crate::features::ui_templates::global(cx);
        cx.observe_in(&styles, window, |s, _, w, cx| s.apply_appearance(w, cx)).detach();
        cx.observe_window_bounds(window, Self::window_bounds_changed)
            .detach();
        cx.observe_window_activation(window, Self::window_activated)
            .detach();
        cx.observe_window_visibility(window, Self::window_visibility_changed)
            .detach();
        if let Some(telemetry) = crate::features::telemetry::global(cx) {
            cx.observe(&telemetry, |_, _, cx| cx.notify()).detach();
        }
        match std::env::var("PUPPYONE_CAPTURE_SURFACE").as_deref() {
            Ok("settings") => s.open_modal(Modal::Task(Task::Settings), cx),
            Ok("feedback") => s.open_modal(Modal::Task(Task::Feedback), cx),
            _ => {}
        }
        if let Some(open) = plan.open_first {
            s.session
                .project
                .update(cx, |p, _| p.record.open_first = open);
        }
        #[cfg(feature = "dev-capture")]
        dev::capture_scenario::prepare_surface(&mut s, window, cx);
        if let Some(file) = plan
            .file
            .and_then(|(path, hold)| file_mode::FileTarget::of(path).map(|file| (file, hold)))
        {
            s.bind_file(file.0, file.1, window, cx);
        } else if let Some(path) = plan.workspace {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(path)));
        } else if plan.restore_last {
            s.session
                .project
                .update(cx, |p, _| p.record.restore_last = true);
        }
        windows::register(window, cx);
        cx.on_focus_lost(window, |s, window, cx| {
            if !s.dialogs.read(cx).is_empty()
                && let Some(target) = window.focus_lost_restore_target(cx)
            {
                target.focus(window, cx);
            }
        })
        .detach();
        s.hydrate_initial_preferences(window, cx);
        if s.is_agent_view(cx) && s.launch_folder_pending(cx) {
            s.agent
                .sessions
                .update(cx, |s, _| s.waiting_for_launch = true);
        }
        let desired_view = s.workspace_view(cx);
        if s.applied_view != desired_view {
            s.apply_workspace_view(desired_view, window, cx);
        }
        s.constrain_window(window, cx);
        s.push_explorer_host(window, cx);
        s.sync_editor_start(cx);
        s.sync_session_view(cx);
        s.sync_window_title(window, cx);
        s
    }
    fn wire<T: EventEmitter<E>, E: 'static>(
        &self,
        owner: &Entity<T>,
        on: fn(&mut Self, &E, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.route(owner, on, window, cx);
        cx.observe(owner, |_, _, cx| cx.notify()).detach();
    }
    fn route<T: EventEmitter<E>, E: 'static>(
        &self,
        owner: &Entity<T>,
        on: fn(&mut Self, &E, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(owner, window, move |s, _, event, w, cx| on(s, event, w, cx))
            .detach();
    }
    pub(super) fn file_mode(&self) -> bool {
        self.file.is_some()
    }
    /// Active outer workspace shell (always `Files` in File Mode).
    pub(super) fn workspace_view(&self, cx: &App) -> WorkspaceView {
        if self.file_mode() {
            WorkspaceView::Files
        } else {
            self.prefs.store.read(cx).state.workspace_view
        }
    }
    /// Whether the window is currently rendering Puppy Two's Agent outer shell.
    pub(super) fn is_agent_view(&self, cx: &App) -> bool {
        self.workspace_view(cx) == WorkspaceView::Agent
    }
    fn files<'a>(&self, cx: &'a App) -> &'a Documents {
        self.session.docs.read(cx)
    }
    /// Home is an IDE surface. A pending project navigation or loss of a
    /// workspace must never replace the ADE canvas, even for one frame.
    fn home_visible(&self, cx: &App) -> bool {
        if self.is_agent_view(cx) || self.file_mode() || self.opening(cx) {
            return false;
        }
        let project = self.session.project.read(cx);
        !project.record.fixture && (project.home || self.files(cx).workspace.is_none())
    }
    fn restoring(&self, cx: &App) -> bool {
        self.session.project.read(cx).restoring(cx)
    }
    fn opening(&self, cx: &App) -> bool {
        self.session.project.read(cx).opening(cx)
    }
    #[cfg(feature = "dev-capture")]
    pub fn lab_home(&mut self, played: bool, cx: &mut Context<Self>) {
        self.session
            .project
            .update(cx, |p, _| p.record.fixture = false);
        self.frame.captured = true;
        self.home.update(cx, |h, _| h.lab(played));
        self.sync_session_view(cx);
    }
    fn modal(&self, cx: &App) -> bool {
        !self.dialogs.read(cx).is_empty()
            || self.transfers.read(cx).choosing()
            || (self.files(cx).error.is_some() && !self.files(cx).cloud_conflict())
    }
    fn show_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        let error = error.into();
        self.dialogs.update(cx, |d, cx| d.show_error(error, cx));
    }
    fn open_modal(&mut self, modal: Modal, cx: &mut Context<Self>) {
        self.dialogs.update(cx, |d, cx| d.open(modal, cx));
    }
    fn close_modal(&mut self, matches: impl Fn(&Modal) -> bool, cx: &mut Context<Self>) {
        self.dialogs
            .update(cx, |d, cx| while d.remove(&matches, cx).is_some() {});
    }
    fn focus_dialogs(&self, window: &mut Window, cx: &mut App) {
        let focus = self.dialogs.read(cx).focus_handle().clone();
        focus.focus(window, cx);
    }
    fn launch_folder_pending(&self, cx: &App) -> bool {
        self.session.project.read(cx).record.restore_last || self.files(cx).opening_root()
    }
    fn receive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::platform::watchdog::activity("shell.receive");
        self.sync_cloud_attempts(cx);
        let pumped = self.session.project.update(cx, |p, cx| p.pump(cx));
        self.route_pumped(pumped, window, cx);
        self.sync_cloud_attempts(cx);
        if self.agent.sessions.read(cx).waiting_for_launch && !self.launch_folder_pending(cx) {
            self.agent
                .sessions
                .update(cx, |s, cx| s.launch_settled(window, cx));
        }
        self.push_explorer_host(window, cx);
        self.sync_editor(window, cx);
        self.sync_dialog_status(cx);
        self.sync_session_view(cx);
        self.sync_window_title(window, cx);
        self.session
            .project
            .update(cx, |p, cx| p.sync_opening_focus(window, cx));
        if self.files(cx).allow_quit {
            self.finish_close(window, cx);
        }
    }
    fn hosted_project(&self, cx: &App) -> Option<String> {
        self.session.project.read(cx).hosted(cx)
    }
    fn right_shows(&self, surface: Surface, cx: &App) -> bool {
        self.sidebar.read(cx).shows(surface, cx)
    }
    fn guard_cloud_history(&mut self, cx: &mut Context<Self>) {
        let project = self.hosted_project(cx);
        self.sidebar
            .update(cx, |s, cx| s.guard_cloud_history(project.as_deref(), cx));
    }
    pub fn workspace_root(&self, cx: &App) -> Option<PathBuf> {
        self.session.project.read(cx).root(cx)
    }
    pub fn opening_folder(&self, cx: &App) -> Option<PathBuf> {
        self.files(cx)
            .preparing_root()
            .map(std::path::Path::to_path_buf)
    }
    /// `DesktopSidebarFooterNavigation`: Settings, Help and the busy cue (Files shell).
    fn footer(&self, cx: &mut Context<Self>) -> SidebarFooter {
        let busy = self.session.project.read(cx).picking
            || self.files(cx).busy()
            || self.files(cx).folder_busy
            || self.explorer.session.read(cx).busy();
        let shell = cx.weak_entity();
        SidebarFooter::new(move |command, window, cx| {
            let _ = shell.update(cx, |s, cx| s.command(command, window, cx));
        })
        .task(self.dialogs.read(cx).task())
        .busy(busy)
    }
    fn editor_gate(&self, cx: &App) -> editor_area::EditorGate {
        editor_area::EditorGate {
            modal: self.modal(cx)
                || self.agent.bench.read(cx).dialog_open()
                || self.cloud.read(cx).screen_shown(cx)
                || (!self.file_mode()
                    && self.is_agent_view(cx)
                    && !self.right_shows(Surface::Preview, cx)),
            home: self.home_visible(cx),
            dark: self.prefs.dark,
            theme: crate::file_bench::tokens::theme_key(),
        }
    }
    fn gate_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (gate, start) = (self.editor_gate(cx), self.start_context(cx));
        window_sync::sync_editor_area(&self.editor, false, start, gate, false, window, cx);
    }
    fn sync_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (gate, start, fm) = (self.editor_gate(cx), self.start_context(cx), self.file_mode());
        window_sync::sync_editor_area(&self.editor, fm, start, gate, true, window, cx);
        let active_path = self
            .session
            .docs
            .read(cx)
            .opened()
            .map(|(_, p)| p.to_string_lossy().into_owned());
        self.cloud
            .update(cx, |c, cx| c.set_active_document_path(active_path, cx));
    }
    fn sync_window_title(&mut self, window: &mut Window, cx: &App) {
        let file = self.file.as_ref().map(|f| {
            let t = &f.read(cx).target;
            (t.name.clone(), t.path.clone(), false)
        });
        let root = self.workspace_root(cx);
        let name = self.session.project.read(cx).record.name.clone();
        self.session.apply_title(window, file, root, &name);
    }
    /// Active IDE project-rail width for the current top-level shell: always
    /// `0.` in File Mode and ADE View (`WorkspaceView::Agent`).
    pub(super) fn active_rail_width(&self, cx: &App) -> f32 {
        if self.file_mode() {
            0.
        } else {
            self.chrome.read(cx).rail_width_for(self.workspace_view(cx))
        }
    }
    fn constrain_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_mode() {
            let rail = self.active_rail_width(cx);
            window_sync::constrain_window_to_panes(&self.panes, rail, window, cx);
        }
    }
}
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame.begin_render(window, cx);
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        if let Some(page) = ade_intro::page(self, window, cx) {
            return page;
        }
        let (t, file, home) = (cx.palette(), self.file_mode(), self.home_visible(cx));
        let is_agent = self.is_agent_view(cx);
        let rail = self.active_rail_width(cx);
        let headerless =
            !home && !file && self.prefs.store.read(cx).state.experimental.hidden_header;
        self.frame
            .align_window_buttons(window, is_agent && headerless);
        let header_h = if headerless { 0. } else { theme::HEADER };
        let settle = cx.reduce_motion() || self.agent.overview.flying_in();
        let mut panes = self
            .panes
            .read(cx)
            .frames_with_header(w, h, rail, header_h, settle);
        if is_agent && !file {
            self.agent
                .overview
                .arrange(&mut panes, w, self.sidebar_computers(cx));
        }
        let html_chat_shown = file
            && self.file.as_ref().is_some_and(|f| f.read(cx).is_html())
            && (panes.end.is_some()
                || self.panes.read(cx).right().open
                || self.panes.read(cx).dragging().is_some());
        self.frame.layout = if file && !html_chat_shown {
            Layout::new(w, h, 0., 0., 0.)
        } else {
            panes.layout
        };
        let plane = (!home && panes.start.is_some()).then(|| self.frame.layout.explorer_plane());
        let opening = !home
            && self.opening(cx)
            && (!is_agent || !self.session.project.read(cx).silent_opening(cx));
        let editor_body = chrome::seam::editor_body(self.frame.layout.editor, headerless);
        let screen_expanded = self.cloud.read(cx).screen_expanded(cx);
        let screen = (!home && !file && !opening)
            .then(|| {
                let stage = self.active_screen_stage(
                    is_agent,
                    &panes,
                    editor_body,
                    headerless,
                    w,
                    h,
                    window,
                    cx,
                )?;
                let animate = !cfg!(test) && !cx.reduce_motion();
                Some(self.cloud.read(cx).screen_layout(stage, animate, cx))
            })
            .flatten();
        let crossing = screen.as_ref().is_some_and(|s| s.crossing());
        if panes.running || screen.as_ref().is_some_and(|s| s.moving()) {
            window.request_animation_frame();
        }
        self.sync_web_hosts(crossing, window, cx);
        let weak = cx.weak_entity();
        let mut root = on_shell_actions(
            div()
                .id("gpui-shell")
                .when(home, |d| d.key_context("Homepage"))
                .relative()
                .size_full()
                .font(crate::ui::fonts::font(
                    crate::typography::fonts::Role::Ui,
                    cx,
                ))
                .text_size(px(theme::font_size(theme::FONT)))
                .text_color(t.text)
                .capture_key_down(cx.listener(Self::overview_key))
                .on_modifiers_changed(cx.listener(Self::overview_modifiers))
                .track_focus(&self.frame.focus),
            move |command, window, cx| {
                let _ = weak.update(cx, |s, cx| s.command(command, window, cx));
            },
        );
        if file {
            root = root.child(
                self.file
                    .clone()
                    .map(|f| f.into_any_element())
                    .unwrap_or_else(|| Empty.into_any_element()),
            );
            if !opening && html_chat_shown {
                root = root.children(panes::edges(&self.panes, &panes, w, 0., window, cx));
            }
            return root.child(self.dialogs.clone());
        }
        let live = screen
            .as_ref()
            .and_then(|s| self.cloud.read(cx).screen_live(s, cx));
        let screens = views::ScreenLayers::new(live, crossing || screen_expanded);
        let frame = views::ViewFrame {
            w,
            h,
            home,
            opening,
            headerless,
            rail,
            plane,
            layout: self.frame.layout,
            panes: &panes,
        };
        let folder_notices = if !home && !opening { self.folder_notices(cx) } else { Default::default() };
        let layers = if is_agent {
            let preview_open = self.right_shows(Surface::Preview, cx);
            let preferences = self.prefs.store.read(cx);
            let selected = preferences.state.experimental.workbench_template.clone();
            let template = self
                .agent
                .template_frame(selected.as_deref(), &frame, window, cx);
            let overview = overview::layers(self, &frame, window, cx);
            let (mut layers, has_header) = views::render_ade_shell(
                views::AdeShellHandles {
                    template,
                    overview_main: overview.main,
                    overview_end: overview.end,
                    chrome: &self.chrome,
                    panes: &self.panes,
                    project: &self.session.project,
                    agent_sidebar: &self.agent.sidebar,
                    sessions: &self.agent.sessions,
                    agent_bench: &self.agent.bench,
                    explorer_session: &self.explorer.session,
                    editor: &self.editor,
                    sidebar: &self.sidebar,
                    cloud: &self.cloud,
                    bench_top_state: &self.agent.bench_top_state,
                    preview_open,
                    folder_notices,
                },
                frame,
                screens,
                window,
                cx,
            );
            self.agent.bench_has_header = has_header;
            layers.extend(overview.sash);
            layers.extend(overview.flight);
            layers
        } else {
            let footer = self.footer(cx);
            views::render_ide_shell(
                views::IdeShellHandles {
                    chrome: &self.chrome,
                    panes: &self.panes,
                    home: &self.home,
                    project: &self.session.project,
                    explorer: &self.explorer.view,
                    explorer_session: &self.explorer.session,
                    editor: &self.editor,
                    sidebar: &self.sidebar,
                    cloud: &self.cloud,
                    footer,
                    folder_notices,
                },
                frame,
                screens,
                window,
                cx,
            )
        };
        root.children(layers)
            .child(self.transfers.clone())
            .child(self.dialogs.clone())
    }
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod integration_tests;
