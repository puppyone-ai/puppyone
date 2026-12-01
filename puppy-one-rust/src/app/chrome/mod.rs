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
    right_sidebar::{RightSidebar, Surface},
    session::{DocumentSession, SessionView},
    window_cloud::WindowCloud,
};
use crate::features::settings::{PreferencesStore, WorkspaceView, observe_slice};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Button, ButtonVariant, Icon, IconButton, ProductIcon};
use crate::workspace::cloud::catalog::Item;
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};
#[cfg(test)]
pub(super) use project_menu::PROJECT_MIN_WIDTH;
use std::path::PathBuf;

/// Optical vertical lift for single-line Header text on macOS: GPUI centers a
/// line box using `(ascent + descent) / 2`, which leaves `.SystemUIFont`
/// (SF Pro) glyphs sitting ~1.5px below the geometric centerline of the
/// traffic lights, place icons (`💻` / `☁` / `SpaceMark`), and vertical divider.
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
        cx.observe(&owners.panes, |_, _, cx| cx.notify()).detach();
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
    /// The width the panes share: the window, less the project rail.
    pub fn rail_width(&self) -> f32 {
        if self.rail {
            theme::metric::PROJECT_RAIL_WIDTH
        } else {
            0.
        }
    }
    pub fn rail_shown(&self) -> bool {
        self.rail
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

    /// Compact segmented switcher between Puppy One's `Files` outer shell and
    /// Puppy Two's `Agent` outer shell. When `compact` is true (e.g. narrow
    /// headerless sidebar), labels collapse to icons with tooltips so the bar
    /// never clips.
    pub(super) fn view_switcher(&self, compact: bool, cx: &App) -> AnyElement {
        use crate::localization::t as tr;
        let t = cx.palette();
        let ty = theme::ty().header;
        let active = self.workspace_view(cx);
        let pill = |id: &'static str,
                    selector: &'static str,
                    selected: bool,
                    icon: AnyElement,
                    label: &'static str,
                    tip: &'static str,
                    target: WorkspaceView| {
            let fg = if selected { t.text } else { t.muted };
            let bg = if selected {
                t.selected
            } else {
                theme::fade(t.hover, 0.)
            };
            let hover_bg = if selected { t.selected } else { t.hover };
            h_flex()
                .id(id)
                .debug_selector(move || selector.into())
                .h(px(22.))
                .px(px(if compact { 6. } else { 7. }))
                .gap(px(4.))
                .items_center()
                .rounded(px(5.))
                .bg(bg)
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .text_color(fg)
                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .tooltip(crate::ui::components::tooltip(tr(tip)))
                .on_click(
                    self.listener(move |s, _, _, cx| s.command(Command::SetWorkspaceView(target), cx)),
                )
                .child(icon)
                .when(!compact, |d| {
                    d.child(
                        div()
                            .when(HEADER_TEXT_OPTICAL_Y != 0., |d| {
                                d.relative().top(px(HEADER_TEXT_OPTICAL_Y))
                            })
                            .child(tr(label)),
                    )
                })
        };

        let files_selected = active == WorkspaceView::Files;
        let agent_selected = active == WorkspaceView::Agent;
        h_flex()
            .id("workspace-view-switcher")
            .debug_selector(|| "workspace-view-switcher".into())
            .h(px(26.))
            .p(px(2.))
            .gap(px(2.))
            .flex_shrink_0()
            .items_center()
            .rounded(px(7.))
            .bg(theme::alpha(t.hover, 0.55))
            .border_1()
            .border_color(theme::alpha(t.border, 0.55))
            .child(pill(
                "view-switch-files",
                "view-switch-files",
                files_selected,
                Icon::product(ProductIcon::Folder)
                    .with_size(px(12.5))
                    .stroke(1.65)
                    .color(if files_selected { t.text } else { t.muted })
                    .into_any_element(),
                "puppytwo.view.files",
                "puppytwo.view.switchToFiles",
                WorkspaceView::Files,
            ))
            .child(pill(
                "view-switch-agent",
                "view-switch-agent",
                agent_selected,
                Icon::new("agent-entry")
                    .with_size(px(12.5))
                    .stroke(1.7)
                    .color(if agent_selected { t.text } else { t.muted })
                    .into_any_element(),
                "puppytwo.view.agents",
                "puppytwo.view.switchToAgents",
                WorkspaceView::Agent,
            ))
            .into_any_element()
    }

    /// Sidebar expand button shown only while the Explorer is collapsed
    /// (Files shell).
    pub(super) fn expand_explorer(&self) -> AnyElement {
        use crate::localization::t as tr;
        IconButton::new("expand-explorer", "panel-left")
            .debug_selector(|| "expand-explorer".into())
            .label(tr("shared-ui.explorer.expandSidebar"))
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleExplorer, cx)))
            .into_any_element()
    }

    /// Agent-shell leading button that toggles the left Agent sidebar.
    pub(super) fn toggle_sidebar_button(&self, open: bool) -> AnyElement {
        use crate::localization::t as tr;
        let label = tr(if open {
            "puppytwo.sidebar.collapse"
        } else {
            "puppytwo.sidebar.expand"
        });
        IconButton::new("expand-explorer", "panel-left")
            .debug_selector(|| "expand-explorer".into())
            .label(label)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleExplorer, cx)))
            .into_any_element()
    }

    /// Agent-shell trailing button that toggles the right Inspector Drawer,
    /// mirroring [`Self::toggle_sidebar_button`] on the opposite screen edge.
    pub(super) fn toggle_right_sidebar_button(&self, open: bool) -> AnyElement {
        use crate::localization::t as tr;
        let label = tr(if open {
            "puppytwo.inspector.collapse"
        } else {
            "puppytwo.inspector.expand"
        });
        IconButton::new("toggle-right-sidebar", "panel-right")
            .debug_selector(|| "toggle-right-sidebar".into())
            .label(label)
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleRightSidebar, cx)))
            .into_any_element()
    }

    /// Agent-shell New thread button in the left Agent sidebar header.
    pub(super) fn new_thread_button(&self) -> AnyElement {
        use crate::localization::t as tr;
        IconButton::new("agent-sidebar-new-thread", "plus")
            .debug_selector(|| "agent-sidebar-new-thread".into())
            .label(tr("puppytwo.sidebar.new"))
            .w(px(theme::control()))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .on_click(self.listener(|s, _, _, cx| s.command(Command::NewThread, cx)))
            .into_any_element()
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
            actions.push(self.view_switcher(false, cx));
            actions.extend(self.sign_in_button(cx));
            return actions;
        }
        actions.push(self.view_switcher(false, cx));
        let has_more_tools = session.device.is_some()
            || hosted
            || o.cloud.read(cx).computer_control(cx).is_some()
            || changes
            || agent;
        if has_more_tools {
            actions.push(header::action_divider(cx));
        }
        let sidebar = o.sidebar.read(cx);
        // `DeviceFolderHeaderActions`: what that computer allows here, and
        // nothing of this computer's own.
        if session.device.is_some() {
            use crate::features::hosts::Tool;
            use gpui_kit::base::Selectable as _;
            for tool in sidebar.host_tools.read(cx).tools() {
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
            let status = header::GitTitlebarStatus::of(sidebar.source_control.read(cx));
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
            let introduced = coachmarks.active() == Some(Coachmark::Agent);
            let button = header::agent_entry(sidebar.shows(Surface::Agent, cx))
                .when(introduced, |b| b.variant(ButtonVariant::TitlebarCoachmark))
                .on_click(self.listener(|s, _, _, cx| s.command(Command::ToggleRightSidebar, cx)))
                .into_any_element();
            actions.push(coachmarks.anchor(Coachmark::Agent, button));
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
            bar = bar.action(self.view_switcher(false, cx));
            if let Some(email) = account::email(cx) {
                return bar.action(self.account(&email, cx));
            }
            return self.sign_in(bar, cx);
        }
        if self.workspace_view(cx) == WorkspaceView::Agent {
            let mut bar = header::TitleBar::new();
            let panes = o.panes.read(cx);
            let left_open = panes.explorer().open;
            let right_open = panes.right().open;
            bar = bar.leading(self.toggle_sidebar_button(left_open));
            bar = bar.leading(self.view_switcher(false, cx));
            if self.shows_project() {
                bar = bar.leading(self.project_context(self.rail, false, cx));
            }
            return bar.action(self.toggle_right_sidebar_button(right_open));
        }
        let mut bar = header::TitleBar::new();
        if !o.panes.read(cx).explorer().open {
            bar = bar.leading(self.expand_explorer());
        }
        if self.shows_project() {
            bar = bar.leading(self.project_context(self.rail, false, cx));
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
