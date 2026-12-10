//! The window's chrome (`DesktopWindowChrome`): the Header with its project
//! switcher, place menu, Cloud tools, Changes and Agent entries; the
//! project rail (`ProjectSwitcherRail`); the one Header popover that is
//! open; and the owners of what hangs off them — the project actions menu
//! and the Header introductions.
//!
//! [`WindowChrome`] is an entity: it renders the Header as its view and the
//! rail from a read ([`WindowChrome::rail`]), reads the window's other
//! owners while it draws, takes what the window shows as a
//! [`SessionView`], and asks the window for everything else
//! ([`ChromeEvent`]).
mod account;
pub(super) mod ade;
pub(super) mod navigation;
mod project_menu;
mod rail;
pub(super) mod seam;
pub(super) mod window_frame;

use super::{
    Command,
    coachmarks::{Coachmark, HeaderCoachmarks},
    editor_area::EditorArea,
    header,
    home::Homepage,
    panes::PaneLayout,
    project::ProjectLifecycle,
    project_actions::ProjectActions,
    right_sidebar::{ActiveComputerBadge, RightSidebar, Surface},
    session::{DocumentSession, SessionView},
    window_cloud::WindowCloud,
};
use crate::features::settings::{PreferencesStore, WorkspaceView, observe_slice};
use crate::theme;
use crate::ui::components::{Button, ButtonVariant, IconButton};
use crate::workspace::cloud::catalog::Item;
use gpui::{prelude::*, *};
#[cfg(test)]
pub(super) use project_menu::PROJECT_MIN_WIDTH;
use std::path::PathBuf;

/// Optical vertical lift for single-line Header text on macOS: GPUI centers a
/// line box using `(ascent + descent) / 2`, which leaves `.SystemUIFont`
/// (SF Pro) glyphs sitting ~1.5px below the geometric centerline of the
/// traffic lights, place icons (`💻` / `☁` / `MachineMark`), and vertical divider.
pub(in crate::app) const HEADER_TEXT_OPTICAL_Y: f32 =
    crate::platform::conventions::Conventions::current().header_text_optical_y();

/// Header popovers the chrome holds: one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Project,
    /// `ProjectPlaceMenu`: the places and the account.
    Place,
    /// The Homepage brand's navigation (`OnboardingBrandLockup`).
    Brand,
    /// The signed-in account at the Homepage Header's end.
    Account,
}
/// What the chrome asks of the window.
pub(super) enum ChromeEvent {
    Command(Command),
    /// A Header popover opened or closed.
    Popover(Option<Popover>),
    /// The project menu's entry: enter it here.
    OpenItem(Box<Item>),
    /// A rail project: enter it here.
    OpenProject(PathBuf),
    /// The account's catalog, loaded again (`Retry`).
    RefreshCatalog,
    /// The project rail came or went: the panes share another width.
    RailChanged,
    /// A tool of the other computer's folder, shown or hidden.
    HostTool(crate::features::hosts::Tool),
    /// A place, the account or Home, from a navigation menu.
    Navigate(navigation::Navigate),
}

/// The window's other owners, read while the chrome draws.
pub(super) struct Owners {
    pub preferences: Entity<PreferencesStore>,
    pub docs: Entity<DocumentSession>,
    pub project: Entity<ProjectLifecycle>,
    pub panes: Entity<PaneLayout>,
    pub sidebar: Entity<RightSidebar>,
    pub source_control: Entity<crate::features::source_control::SourceControl>,
    pub host_tools: Entity<crate::features::hosts::HostTools>,
    pub home: Entity<Homepage>,
    pub cloud: Entity<WindowCloud>,
    pub editor: Entity<EditorArea>,
}

pub(super) struct WindowChrome {
    session: SessionView,
    owners: Owners,
    /// `ProjectRowActions`, opened from the Homepage, the rail and the menu.
    pub project_actions: Entity<ProjectActions>,
    /// The Header introductions.
    pub coachmarks: Entity<HeaderCoachmarks>,
    /// The Header popover that is open: one at a time.
    pub popover: Option<Popover>,
    /// The project button's focus.
    pub project_focus: FocusHandle,
    /// A project path the Header menu just copied, and when.
    copied_path: Option<(String, std::time::Instant)>,
    /// The project rail replaces the Header's project button.
    rail: bool,
    /// The rail's projects in the slots they were first shown in.
    rail_slots: std::cell::RefCell<Vec<std::path::PathBuf>>,
    /// Cached collapsed-trigger computer badge to avoid redundant notify cycles.
    last_computer_badge: Option<ActiveComputerBadge>,
    /// Last committed `panes.right().open` observed by chrome, plus a monotone
    /// collapse generation so the collapsed trigger fades in smoothly once after
    /// each drawer close (while appearing immediately on cold window open).
    last_right_open: bool,
    right_collapse_gen: u64,
    /// Whether the project's history goes back / forward (the arrows).
    history: (bool, bool),
    weak: WeakEntity<Self>,
}
impl EventEmitter<ChromeEvent> for WindowChrome {}

impl WindowChrome {
    pub fn new(
        owners: Owners,
        project_actions: Entity<ProjectActions>,
        coachmarks: Entity<HeaderCoachmarks>,
        cx: &mut Context<Self>,
    ) -> Self {
        // A project's actions take the place of any Header popover.
        cx.subscribe(&project_actions, |s, _, event, cx| {
            if let super::project_actions::ActionsEvent::Opened = event {
                s.show_popover(None, cx);
            }
        })
        .detach();
        cx.observe(&coachmarks, |_, _, cx| cx.notify()).detach();
        cx.observe(&owners.panes, |s, panes, cx| {
            let right_open = panes.read(cx).right().open;
            if s.last_right_open && !right_open {
                s.right_collapse_gen = s.right_collapse_gen.wrapping_add(1);
            }
            s.last_right_open = right_open;
            cx.notify();
        })
        .detach();
        cx.observe(&owners.sidebar, |s, _, cx| {
            let next = s.active_computer_badge(cx);
            if s.last_computer_badge.as_ref() != Some(&next) {
                s.last_computer_badge = Some(next);
                cx.notify();
            }
        })
        .detach();
        cx.observe(&owners.cloud, |_, _, cx| cx.notify()).detach();
        // The arrows follow the project's history as the editors move.
        cx.observe(&owners.editor, |s, editor, cx| {
            let history = editor.read(cx).history_available(cx);
            if s.history != history {
                s.history = history;
                cx.notify();
            }
        })
        .detach();
        let cloud_screen = owners.cloud.read(cx).screen.clone();
        cx.observe(&cloud_screen, |_, _, cx| cx.notify()).detach();
        let spaces = crate::features::cloud::global_machines(cx);
        cx.observe(&spaces, |_, _, cx| cx.notify()).detach();
        observe_slice(
            &owners.preferences,
            |store| store.state.workspace_view,
            |_: &mut Self, _, cx| cx.notify(),
            cx,
        )
        .detach();
        // The titlebar's update action follows the update service.
        if let Some(updates) = crate::features::updates::global(cx) {
            cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        }
        // The project rail takes room from the panes.
        observe_slice(
            &owners.preferences,
            |store| store.state.project_switcher_rail,
            |s: &mut Self, rail, cx| {
                s.rail = *rail;
                cx.emit(ChromeEvent::RailChanged);
                cx.notify();
            },
            cx,
        )
        .detach();
        let rail = owners.preferences.read(cx).state.project_switcher_rail;
        let last_right_open = owners.panes.read(cx).right().open;
        let history = owners.editor.read(cx).history_available(cx);
        Self {
            session: SessionView::default(),
            owners,
            project_actions,
            coachmarks,
            popover: None,
            project_focus: cx.focus_handle(),
            copied_path: None,
            rail,
            rail_slots: Default::default(),
            last_computer_badge: None,
            last_right_open,
            right_collapse_gen: 0,
            history,
            weak: cx.weak_entity(),
        }
    }
    /// What the window shows changed.
    pub fn set_session(&mut self, session: SessionView, cx: &mut Context<Self>) {
        if self.session != session {
            self.coachmarks
                .update(cx, |c, cx| c.set_session(session.clone(), cx));
            self.session = session;
            cx.notify();
        }
    }
    /// The window opened or closed a popover.
    pub fn set_popover(&mut self, popover: Option<Popover>, cx: &mut Context<Self>) {
        if self.popover != popover {
            self.popover = popover;
            cx.notify();
        }
    }
    /// A popover of the chrome's own opened or closed: the window decides.
    fn show_popover(&mut self, popover: Option<Popover>, cx: &mut Context<Self>) {
        cx.emit(ChromeEvent::Popover(popover));
    }
    fn command(&self, command: Command, cx: &mut Context<Self>) {
        cx.emit(ChromeEvent::Command(command));
    }
    /// Dedicated ADE View (`WorkspaceView::Agent`) chrome facade with zero
    /// access to IDE single-project switchers, rails, or coachmarks.
    pub(in crate::app) fn ade(&self) -> ade::AdeChrome<'_> {
        ade::AdeChrome::new(self)
    }
    /// The width the panes share: the window, less the IDE project rail.
    /// Always `0.` outside IDE View (`WorkspaceView::Files`).
    pub fn rail_width_for(&self, view: WorkspaceView) -> f32 {
        if self.rail_shown_for(view) {
            theme::metric::PROJECT_RAIL_WIDTH
        } else {
            0.
        }
    }
    /// Whether the IDE left `ProjectSwitcherRail` is active in `view`.
    pub fn rail_shown_for(&self, view: WorkspaceView) -> bool {
        view == WorkspaceView::Files && self.rail
    }
    /// Raw IDE project-rail width (used by `rail.rs` inside `IdeShell`).
    pub(super) fn rail_width(&self) -> f32 {
        if self.rail {
            theme::metric::PROJECT_RAIL_WIDTH
        } else {
            0.
        }
    }
    /// A handler for a part drawn from a read (the rail and headerless pane
    /// bars).
    fn listener<E: ?Sized>(
        &self,
        f: impl Fn(&mut Self, &E, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        crate::ui::listener(&self.weak, f)
    }

    /// The project being entered in this window, named as its Header will
    /// name it (`projectOpening.projectName`).
    pub(in crate::app) fn opening_project_name(&self, cx: &App) -> Option<String> {
        let o = &self.owners;
        let docs = o.docs.read(cx);
        if docs.cloud_opening().is_some() {
            let project = o.project.read(cx).record.cloud.clone()?;
            return Some(
                o.home
                    .read(cx)
                    .project_items(cx)
                    .into_iter()
                    .find(|i| i.cloud_project.as_deref() == Some(project.as_str()))
                    .map(|i| i.label)
                    .unwrap_or(project),
            );
        }
        let root = docs.preparing_root()?;
        Some(
            o.preferences
                .read(cx)
                .state
                .recent_projects
                .iter()
                .find(|p| p.path == root)
                .map(|p| p.name.clone())
                .or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default(),
        )
    }

    /// Whether this project window names a place / project.
    pub(super) fn shows_project(&self) -> bool {
        self.session.workspace || self.session.fixture || self.session.opening
    }

    /// Active outer workspace shell (`Files` vs `Agent`).
    pub(super) fn workspace_view(&self, cx: &App) -> WorkspaceView {
        self.owners.preferences.read(cx).state.workspace_view
    }

    /// Sidebar expand button shown only while the Explorer is collapsed
    /// (Files shell).
    pub(super) fn expand_explorer(&self) -> AnyElement {
        use crate::localization::t as tr;
        let shortcut = crate::platform::conventions::Conventions::current()
            .format_primary_shortcut("\\");
        IconButton::new("expand-explorer", "panel-left")
            .debug_selector(|| "expand-explorer".into())
            .label(tr("shared-ui.explorer.expandSidebar"))
            .tooltip_shortcut(shortcut)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleExplorer, cx)))
            .into_any_element()
    }

    /// Back and Forward through the documents the project's panes showed
    /// (`Command::NavigateBack` / `NavigateForward`), each dimmed while
    /// there is nothing that way. Only over a project's documents.
    pub(super) fn history_buttons(&self, cx: &App) -> Option<AnyElement> {
        use crate::localization::t as tr;
        use gpui_kit::base::Disableable as _;
        let session = &self.session;
        if !session.workspace
            || session.opening
            || session.file_mode
            || session.home
            || self.owners.cloud.read(cx).screen_shown(cx)
        {
            return None;
        }
        let conventions = crate::platform::conventions::Conventions::current();
        let (back, forward) = self.history;
        let back = IconButton::new("history-back", "chevron-left")
            .debug_selector(|| "history-back".into())
            .label(tr("editor.history.back"))
            .tooltip_shortcut(conventions.navigate_back_label)
            .disabled(!back)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::NavigateBack, cx)));
        let forward = IconButton::new("history-forward", "chevron-right")
            .debug_selector(|| "history-forward".into())
            .label(tr("editor.history.forward"))
            .tooltip_shortcut(conventions.navigate_forward_label)
            .disabled(!forward)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::NavigateForward, cx)));
        Some(
            gpui_kit::base::h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(2.))
                .child(back)
                .child(forward)
                .into_any_element(),
        )
    }

    /// Active computer identity badge shared by `AdeChrome`.
    ///
    /// `RightSidebar` is the single source of truth for the active computer in
    /// ADE View (`ActiveContext` -> `begin_context_switch` / `set_window_context`),
    /// so the collapsed top-right trigger stays in frame-0 lockstep with the
    /// open drawer — including `Cloud -> This Mac` switches and Dual-Plane
    /// browsing of sleeping Cloud Computers where the underlying
    /// `DocumentSession` may still hold another workspace.
    pub(super) fn active_computer_badge(&self, cx: &App) -> ActiveComputerBadge {
        let capture_hosted = self.owners.cloud.read(cx).capture_hosted();
        self.owners
            .sidebar
            .read(cx)
            .active_computer_badge(None, capture_hosted, cx)
    }

    /// `enableEditorTabsInHeader`: the editor's tabs when placed at the top.
    pub(super) fn project_tabs(&self, cx: &App) -> Option<AnyElement> {
        let o = &self.owners;
        let tabs = o
            .preferences
            .read(cx)
            .state
            .experimental
            .editor_tabs_in_header;
        (!self.session.opening && tabs && o.docs.read(cx).state().is_some())
            .then(|| o.editor.read(cx).tabs(cx).into_any_element())
    }

    /// Trailing actions for a project window: updates, Changes / Cloud /
    /// host tools, the Agent entry, and Sign in. Shared between the normal
    /// Header and the headerless main pane's top strip.
    pub(super) fn project_actions(&self, cx: &App) -> Vec<AnyElement> {
        let o = &self.owners;
        let session = &self.session;
        let opening = session.opening;
        let hosted = if opening {
            session.cloud_opening
        } else {
            session.hosted.is_some() || o.cloud.read(cx).capture_hosted()
        };
        let (changes, agent) = {
            let p = &o.preferences.read(cx).state;
            (
                !hosted && session.root.is_some() && p.header_changes,
                p.header_terminal || hosted,
            )
        };
        let mut actions = Vec::new();
        // `app-status`: an update to download or restart into comes first.
        if let Some(button) =
            header::UpdateButton::new(crate::features::updates::state(cx).as_ref())
        {
            actions.push(
                button
                    .on_click(|_, _, cx| {
                        if let Some(updates) = crate::features::updates::global(cx) {
                            updates.update(cx, |u, cx| u.update_now(cx));
                        }
                    })
                    .into_any_element(),
            );
        }
        if opening {
            actions.extend(self.sign_in_button(cx));
            return actions;
        }
        let sidebar = o.sidebar.read(cx);
        // `DeviceFolderHeaderActions`: what that computer allows here, and
        // nothing of this computer's own.
        if session.device.is_some() {
            use crate::features::hosts::Tool;
            use gpui_kit::base::Selectable as _;
            for tool in o.host_tools.read(cx).tools() {
                let icon = match tool {
                    Tool::Terminal => "square-terminal",
                    Tool::Agent => "agent-entry",
                    Tool::Git => "version-control",
                };
                actions.push(
                    Button::new(("host-tool", tool as usize))
                        .variant(ButtonVariant::Titlebar)
                        .icon(icon)
                        .accessibility_label(tool.label())
                        .tooltip(tool.label())
                        .selected(sidebar.shows_host_tool(tool, cx))
                        .w(px(theme::metric::TITLEBAR_TOOL_ACTION_WIDTH))
                        .on_click(
                            self.listener(move |_, _, _, cx| cx.emit(ChromeEvent::HostTool(tool))),
                        )
                        .into_any_element(),
                );
            }
            actions.extend(self.sign_in_button(cx));
            return actions;
        }
        let coachmarks = self.coachmarks.read(cx);
        let cloud = o.cloud.read(cx);
        if hosted {
            // `CloudWorkspaceHeaderTools`: the Agents entry and the
            // Computer, then a rule before the Agent entry. The project's
            // History is looked at now and then, so it lives in the project
            // menu, not here.
            let agents = cloud.agents_control(cx);
            let computer = cloud.computer_control(cx);
            let tools = agents.is_some() || computer.is_some();
            actions.extend(agents);
            actions.extend(computer);
            if tools && agent {
                actions.push(header::action_divider(cx));
            }
        } else if let Some(computer) = cloud.computer_control(cx) {
            // Computer Mode: the computer on this computer, as a tool.
            actions.push(computer);
            if changes || agent {
                actions.push(header::action_divider(cx));
            }
        }
        if !hosted && changes {
            use gpui_kit::base::Selectable as _;
            let status = header::GitTitlebarStatus::of(o.source_control.read(cx));
            let introduced = coachmarks.active() == Some(Coachmark::Changes);
            let button = header::ChangesButton::new(status)
                .selected(sidebar.shows(Surface::Git, cx))
                .coachmark(introduced)
                .on_click(self.listener(|s, _, _, cx| s.command(Command::Changes, cx)))
                .into_any_element();
            actions.push(coachmarks.anchor(Coachmark::Changes, button));
            if agent {
                actions.push(header::action_divider(cx));
            }
        }
        if agent {
            let button = header::agent_entry(sidebar.shows(Surface::Agent, cx))
                .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleRightSidebar, cx)))
                .into_any_element();
            actions.push(button);
        }
        actions.extend(self.sign_in_button(cx));
        actions
    }

    /// The Header (`DesktopWindowChrome`).
    ///
    /// - The Homepage names the product (once there are projects), says
    ///   what the account's catalog is doing (`HomepageCloudStatus`) and
    ///   ends with the account: its circle, or Sign in.
    /// - A local folder: the Explorer's expand button while it is closed,
    ///   the project and its place, then the app status, Changes and the
    ///   Agent entry, each group set off by a rule.
    /// - A Cloud project (`CloudWorkspaceHeaderTools`): its Agents, a rule
    ///   and the Agent entry, on the theme's own Header.
    fn header(&self, cx: &mut Context<Self>) -> header::TitleBar {
        let o = &self.owners;
        let session = &self.session;
        if session.home {
            let hidden = o.preferences.read(cx).state.experimental.hidden_header;
            // Hiding the Header drops the bar and brand while keeping the
            // page in place and the trailing account circle (or Sign in) so
            // Account and Settings stay reachable.
            let mut bar = header::TitleBar::new().transparent(hidden);
            if !hidden {
                let home = o.home.read(cx);
                let empty = home.project_items(cx).is_empty();
                // `hasProjects || navigation.account`.
                if home.has_projects(cx) || navigation::account_rows(cx) {
                    bar = bar.leading(self.brand(cx));
                }
                if crate::features::flags::cloud_enabled(&o.preferences, cx) {
                    let retry = self.weak.clone();
                    bar = bar.action(header::cloud_status(
                        &o.cloud.read(cx).catalog,
                        session.cloud_opening,
                        empty,
                        move |_, cx| {
                            let _ = retry.update(cx, |_, cx| cx.emit(ChromeEvent::RefreshCatalog));
                        },
                        cx,
                    ));
                }
            }
            if let Some(email) = account::email(cx) {
                return bar.action(self.account(&email, cx));
            }
            return self.sign_in(bar, cx);
        }
        if self.workspace_view(cx) == WorkspaceView::Agent {
            return self.ade().header(cx);
        }
        let cloud = o.cloud.read(cx);
        let members = (!session.opening || session.cloud_opening)
            .then(|| cloud.members_control(cx))
            .flatten();
        let mut bar = header::TitleBar::new().members(members);
        if !o.panes.read(cx).explorer().open {
            bar = bar.leading(self.expand_explorer());
        }
        if self.shows_project() {
            bar = bar.leading(self.project_context(self.rail, false, cx));
        }
        if let Some(history) = self.history_buttons(cx) {
            bar = bar.leading(history);
        }
        if let Some(tabs) = self.project_tabs(cx) {
            bar = bar.tabs(tabs);
        }
        for action in self.project_actions(cx) {
            bar = bar.action(action);
        }
        bar
    }
    /// `windowNavigation.trailing`: Sign in at the Header's end while the
    /// account is available and no one is signed in (`HeaderSignInButton`).
    fn sign_in_button(&self, cx: &App) -> Option<AnyElement> {
        use crate::localization::t as tr;
        if !navigation::signs_in(cx) {
            return None;
        }
        let ty = theme::ty().header;
        Some(
            div()
                .ml(px(4.))
                .child(
                    Button::new("header-sign-in")
                        .debug_selector(|| "header-sign-in".into())
                        .variant(ButtonVariant::Titlebar)
                        .label(tr("cloud.auth.signIn"))
                        .accessibility_label(tr("cloud.auth.signInToCloud"))
                        .pl(px(7.))
                        .pr(px(8.))
                        .text_size(px(ty.content))
                        .line_height(px(ty.line_height))
                        .label_offset_y(px(HEADER_TEXT_OPTICAL_Y))
                        .on_click(self.listener(|_, _, _, cx| {
                            cx.emit(ChromeEvent::Navigate(navigation::Navigate::SignIn))
                        })),
                )
                .into_any_element(),
        )
    }
    fn sign_in(&self, bar: header::TitleBar, cx: &App) -> header::TitleBar {
        match self.sign_in_button(cx) {
            Some(button) => bar.action(button),
            None => bar,
        }
    }
}

impl Render for WindowChrome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.header(cx))
    }
}
