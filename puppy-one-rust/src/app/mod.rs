use crate::{
    documents::Intent,
    editor::workbench::runtime::Runtime as Documents,
    features::settings::WorkspaceView,
    geometry::Rect,
    theme::{self, Theme},
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};
use std::path::PathBuf;
mod agent_sidebar;
mod appearance;
mod audience;
mod chrome;
mod dev;
pub use chrome::Popover;
mod cloud_agents_ui;
mod cloud_authority;
mod cloud_computer_ui;
mod cloud_publish;
pub(crate) mod coachmarks;
mod command;
mod create_space;
mod dialogs;
mod editor_area;
mod editor_start;
mod editor_workbench;
mod explorer;
mod file_mode;
mod file_sheet;
mod header;
mod home;
mod host_sharing;
pub(crate) mod menus;
mod panes;
mod project;
mod project_actions;
mod project_place;
pub(crate) mod right_sidebar;
mod session;
mod sessions;
mod sidebar;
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
    /// Documents runtime, project lifecycle, owner key and applied title.
    session: session::WindowSession,
    /// Shared preferences and what the window projects of them.
    prefs: appearance::WindowPreferences,
    /// Explorer and right sidebar frames: open, width, edge drags and motion.
    panes: Entity<PaneLayout>,
    /// Agent-view session store (machines → Spaces → cards → sessions).
    sessions: Entity<sessions::Sessions>,
    /// Agent-view left sidebar: draws sessions and sends their commands.
    agent_sidebar: Entity<agent_sidebar::AgentSidebar>,
    /// Per-project Explorer session and view (left in Files view, right Inspector in Agent view).
    explorer: explorer::ExplorerPane,
    /// Editor area (main canvas in Files view, right Inspector Preview in Agent view).
    editor: Entity<editor_area::EditorArea>,
    /// Right sidebar (Files shell: Agent/Git/History; Agent shell: Inspector Drawer).
    sidebar: Entity<right_sidebar::RightSidebar>,
    /// The Header, its popovers, the project rail and the introductions.
    chrome: Entity<chrome::WindowChrome>,
    home: Entity<home::Homepage>,
    /// The window's Cloud: catalog, association, publication, Agents, Share.
    cloud: Entity<window_cloud::WindowCloud>,
    /// Window dialogs, bottom to top, and the Settings and Help content.
    dialogs: Entity<DialogLayer>,
    /// A file window's own state (File Mode); `None` for a project window.
    pub(super) file: Option<Entity<file_mode::FileWindow>>,
    /// Last outer shell view applied to `sidebar` and `workbench`.
    applied_view: WorkspaceView,
    /// Whether the Agent-view main-canvas Workbench currently displays its Row-1
    /// pane bar (tracked so `Shell` updates `agent_main_pane` on header changes).
    workbench_has_header: bool,
    /// Shared per-frame `(window_top, leading, captions, rail)` state read by
    /// the Agent-view Workbench's Row-1 chrome provider.
    workbench_top_state: std::rc::Rc<std::cell::Cell<(bool, bool, bool, f32)>>,
    /// The window's own focus and where everything sat last frame.
    frame: WindowFrame,
}
/// The window as a frame: its own focus, where everything sits this frame
/// (pane motion included), and the capture taken of it.
struct WindowFrame {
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
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |s, cx| s.should_close(window, cx))
                .unwrap_or(true)
        });
        crate::features::cloud::account::observe(window, cx, Self::account_changed).detach();
        let hosts = crate::features::hosts::global(cx);
        cx.observe_in(&hosts, window, |s, _, window, cx| {
            s.restore_device(window, cx)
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
        let sidebar = cx.new(|cx| {
            right_sidebar::RightSidebar::new(
                match std::env::var("PUPPYONE_CAPTURE_SURFACE").as_deref() {
                    Ok("changes") => right_sidebar::Surface::Git,
                    Ok("preview") => right_sidebar::Surface::Preview,
                    Ok("files") => right_sidebar::Surface::Files,
                    _ => right_sidebar::Surface::Agent,
                },
                preferences.clone(),
                panes.clone(),
                explorer_view.clone(),
                editor.clone(),
                docs.clone(),
                window,
                cx,
            )
        });
        let (workbench, launcher) = {
            let s = sidebar.read(cx);
            (s.workbench.clone(), s.launcher.clone())
        };
        let sessions = cx.new(|cx| sessions::Sessions::new(workbench, launcher, window, cx));
        let agent_sidebar = cx.new(|cx| agent_sidebar::AgentSidebar::new(sessions.clone(), cx));
        let cloud = cx.new(|cx| {
            window_cloud::WindowCloud::new(
                preferences.clone(),
                catalog,
                sidebar.read(cx).source_control.clone(),
                &dialogs,
                focus.clone(),
                window,
                cx,
            )
        });
        let coachmarks = cx.new(|cx| {
            coachmarks::HeaderCoachmarks::new(
                preferences.clone(),
                sidebar.clone(),
                dialogs.clone(),
                window,
                cx,
            )
        });
        let chrome = cx.new(|cx| {
            chrome::WindowChrome::new(
                chrome::Owners {
                    preferences: preferences.clone(),
                    docs: docs.clone(),
                    project: project.clone(),
                    panes: panes.clone(),
                    sidebar: sidebar.clone(),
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
            session: session::WindowSession {
                docs,
                project,
                key: key.clone(),
                title: None,
            },
            sessions,
            agent_sidebar,
            explorer: explorer::ExplorerPane {
                view: explorer_view,
                session: explorer_session,
            },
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
            workbench_has_header: false,
            workbench_top_state: std::rc::Rc::new(std::cell::Cell::new((false, false, false, 0.))),
            frame: WindowFrame {
                focus,
                captured: false,
                layout: Layout::new(1280., 800., theme::pane::DEFAULT_EXPLORER_WIDTH, 0., 0.),
                #[cfg(feature = "dev-capture")]
                capture_scenario: if cfg!(test) {
                    None
                } else {
                    dev::capture_scenario::CaptureScenario::from_env()
                },
                #[cfg(test)]
                frames: 0,
            },
        };
        s.wire(&s.session.docs.clone(), Self::woke, window, cx);
        s.wire(&s.session.project.clone(), Self::project_event, window, cx);
        s.wire(&s.editor.clone(), Self::editor_event, window, cx);
        s.wire(&s.home.clone(), Self::home_event, window, cx);
        s.wire(&s.chrome.clone(), Self::chrome_event, window, cx);
        s.wire(&s.dialogs.clone(), Self::dialog_event, window, cx);
        s.wire(&s.sidebar.clone(), Self::sidebar_event, window, cx);
        s.wire(&s.sessions.clone(), Self::sessions_event, window, cx);
        s.wire(&s.cloud.clone(), Self::cloud_event, window, cx);
        s.wire(&s.panes.clone(), Self::pane_event, window, cx);
        s.wire(
            &s.explorer.session.clone(),
            Self::explorer_session_event,
            window,
            cx,
        );
        s.wire(&s.explorer.view.clone(), Self::explorer_event, window, cx);
        s.wire(&s.prefs.store.clone(), Self::preferences_event, window, cx);
        cx.observe_in(&s.editor, window, |s, _, w, cx| s.sync_window_title(w, cx))
            .detach();
        let workbench = s.sidebar.read(cx).workbench.clone();
        views::install_workbench_top_chrome(
            &workbench,
            &s.chrome,
            &s.workbench_top_state,
            initial_view == WorkspaceView::Agent,
            cx,
        );
        cx.observe_in(&workbench, window, |s, wb, w, cx| {
            s.gate_editors(w, cx);
            if s.is_agent_view(cx) {
                let has_header = wb.read(cx).has_top_header();
                if s.workbench_has_header != has_header {
                    s.workbench_has_header = has_header;
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe(&s.chrome, |s, _, cx| {
            let panes = s.panes.read(cx);
            if s.is_agent_view(cx)
                && s.workbench_has_header
                && (!panes.explorer().open || !panes.right().open)
            {
                s.sidebar
                    .read(cx)
                    .workbench
                    .clone()
                    .update(cx, |_, cx| cx.notify());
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
        if let Some(catalog) = crate::features::sub_theme_catalog::global(cx) {
            cx.observe_in(&catalog, window, |s, _, w, cx| s.apply_appearance(w, cx))
                .detach();
        }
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
        windows::register(window.window_handle(), cx.weak_entity(), cx);
        cx.on_focus_lost(window, |s, window, cx| {
            if !s.dialogs.read(cx).is_empty()
                && let Some(target) = window.focus_lost_restore_target(cx)
            {
                target.focus(window, cx);
            }
        })
        .detach();
        s.hydrate_initial_preferences(window, cx);
        let desired_view = s.workspace_view(cx);
        if s.applied_view != desired_view {
            s.apply_workspace_view(desired_view, false, window, cx);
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
    /// Active outer workspace shell (`Files` in File Mode or by default).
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
    /// Web hides the workspace chrome on the homepage; so does the native shell.
    fn home_visible(&self, cx: &App) -> bool {
        let project = self.session.project.read(cx);
        if project.record.fixture || self.file_mode() || self.opening(cx) {
            return false;
        }
        if self.is_agent_view(cx) {
            project.home
        } else {
            project.home || self.files(cx).workspace.is_none()
        }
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
    fn receive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::platform::watchdog::activity("shell.receive");
        let pumped = self.session.project.update(cx, |p, cx| p.pump(cx));
        self.route_pumped(pumped, window, cx);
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
                || self.sidebar.read(cx).workbench.read(cx).dialog_open()
                || self.cloud.read(cx).screen_shown(cx)
                || (!self.file_mode()
                    && self.is_agent_view(cx)
                    && !self.right_shows(Surface::Preview, cx)),
            home: self.home_visible(cx),
            dark: self.prefs.dark,
            theme: crate::editor::tokens::theme_key(),
        }
    }
    fn gate_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (gate, start) = (self.editor_gate(cx), self.start_context(cx));
        window_sync::sync_editor_area(&self.editor, false, start, gate, false, window, cx);
    }
    fn sync_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (gate, start, fm) = (self.editor_gate(cx), self.start_context(cx), self.file_mode());
        window_sync::sync_editor_area(&self.editor, fm, start, gate, true, window, cx);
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
    fn constrain_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_mode() {
            let rail = self.chrome.read(cx).rail_width();
            window_sync::constrain_window_to_panes(&self.panes, rail, window, cx);
        }
    }
    fn capture_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame.captured {
            return;
        }
        #[cfg(feature = "dev-capture")]
        if !self.advance_capture_scenario(window, cx) {
            return cx.notify();
        }
        let Some(path) = std::env::var_os("PUPPYONE_SCREENSHOT") else {
            return;
        };
        self.frame.captured = true;
        if let Err(err) = window_sync::schedule_screenshot_capture(
            self.frame.layout,
            PathBuf::from(path),
            window,
            cx,
        ) {
            self.show_error(err, cx);
        }
    }
}
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::platform::watchdog::activity("shell.render");
        #[cfg(test)]
        {
            self.frame.frames += 1;
        }
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let (t, file, home) = (cx.palette(), self.file_mode(), self.home_visible(cx));
        let is_agent = self.is_agent_view(cx);
        let rail = if file {
            0.
        } else {
            self.chrome.read(cx).rail_width()
        };
        let headerless =
            !home && !file && self.prefs.store.read(cx).state.experimental.hidden_header;
        let header_h = if headerless { 0. } else { theme::HEADER };
        let panes =
            self.panes
                .read(cx)
                .frames_with_header(w, h, rail, header_h, cx.reduce_motion());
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
        let screen = (!home && !file && !opening).then(|| {
            let animate = !cfg!(test) && !cx.reduce_motion();
            self.cloud.read(cx).screen_layout(editor_body, animate, cx)
        });
        let crossing = screen.as_ref().is_some_and(|s| s.crossing());
        if panes.running || screen.as_ref().is_some_and(|s| s.moving()) {
            window.request_animation_frame();
        }
        let overlay = !self.dialogs.read(cx).is_empty()
            || self.cloud.read(cx).screen_shown(cx)
            || crossing
            || self.session.docs.read(cx).loading_remote_pane()
            || (!file && is_agent && !self.right_shows(Surface::Preview, cx));
        crate::web_host::set_overlay(window, overlay);
        crate::web_host::frame_drawn(window);
        if !self.frame.captured && std::env::var_os("PUPPYONE_SCREENSHOT").is_some() {
            cx.defer_in(window, |s, w, cx| s.capture_tick(w, cx));
        }
        let mut root = div()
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
            .track_focus(&self.frame.focus);
        root = root.child(if file {
            self.file
                .clone()
                .map(|f| f.into_any_element())
                .unwrap_or_else(|| Empty.into_any_element())
        } else {
            let frame = views::ViewFrame {
                home,
                opening,
                headerless,
                rail,
                plane,
                layout: self.frame.layout,
                panes: &panes,
            };
            if is_agent {
                let (el, has_header) = views::render_agent_view(
                    views::AgentShellHandles {
                        chrome: &self.chrome,
                        panes: &self.panes,
                        agent_sidebar: &self.agent_sidebar,
                        sidebar: &self.sidebar,
                        cloud: &self.cloud,
                        workbench_top_state: &self.workbench_top_state,
                    },
                    frame,
                    window,
                    cx,
                );
                self.workbench_has_header = has_header;
                el
            } else {
                let footer = self.footer(cx);
                views::render_files_view(
                    views::FilesShellHandles {
                        chrome: &self.chrome,
                        panes: &self.panes,
                        explorer: &self.explorer.view,
                        editor: &self.editor,
                        sidebar: &self.sidebar,
                        cloud: &self.cloud,
                        footer,
                    },
                    frame,
                    window,
                    cx,
                )
            }
        });
        let live = screen
            .as_ref()
            .and_then(|s| self.cloud.read(cx).screen_live(s, cx));
        let (live, flying) = if crossing { (None, live) } else { (live, None) };
        root = root.children(live);
        let weak = cx.weak_entity();
        root = on_shell_actions(root, move |command, window, cx| {
            let _ = weak.update(cx, |s, cx| s.command(command, window, cx));
        });
        if home {
            root = root.child(self.home.clone());
        }
        if self.chrome.read(cx).rail_shown() && !home && !file {
            root = root.child(self.chrome.read(cx).rail(h, headerless, cx));
        }
        if opening {
            let explorer = self
                .panes
                .read(cx)
                .explorer()
                .open
                .then_some(self.frame.layout.explorer);
            let auxiliary = panes.end.is_some().then_some(self.frame.layout.auxiliary);
            root = root.children(self.session.project.read(cx).preparation(
                w,
                h,
                explorer,
                auxiliary,
                self.frame.layout.editor,
                cx,
            ));
        }
        if !file && !headerless {
            root = root.child(at(self.frame.layout.header).child(self.chrome.clone()));
        }
        if (!home && !file) || (file && !opening && html_chat_shown) {
            root = root.children(panes::edges(&self.panes, &panes, w, rail, window, cx));
        }
        root = root.children(flying);
        if !home && !opening {
            let end = w - self.frame.layout.editor.right();
            let folder = self.folder_notices(cx);
            let project = self.session.project.downgrade();
            let proj_notices =
                self.session
                    .project
                    .read(cx)
                    .notices(editor_body, end, folder, project);
            let (ew, session) = (self.frame.layout.explorer.w, &self.explorer.session);
            root = root
                .children(proj_notices)
                .children(self.editor.read(cx).notices(editor_body, end, cx))
                .children(explorer::clipboard_notice::stack(session, w, ew, cx))
                .children(self.cloud.read(cx).import_notice_stack(w, ew, cx));
        }
        let chrome = self.chrome.read(cx);
        root = root.child(chrome.project_actions.clone());
        root = root.child(chrome.coachmarks.clone());
        root.child(self.dialogs.clone())
    }
}

#[cfg(test)]
mod tests;
