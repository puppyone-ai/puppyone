//! Outer right-sidebar Context Drawer for ADE View (`WorkspaceView::Agent`),
//! following the streamlined two-row `ade-drawer-cleanup/v3.html` Design B layout:
//!
//! - **Row 1 (always present)**: active Computer mark + name + running dot on
//!   the far left, followed immediately by primary resource tabs (**`Files`**,
//!   plus **`Screen`** only on Cloud Computers with a Screen installed),
//!   flexible spacer, and the `...` computer menu (housing `History` /
//!   `Changes`, inline `Settings`, Cloud / Project settings, and hide action —
//!   no drawer toggle inside the drawer itself).
//! - **Row 2 (only in `Files` / `Preview`)**: folder path breadcrumbs on the
//!   left, Icons / List / Outline view toggles and Search on the right — no
//!   back/forward arrows, no table column header, no bottom path bar.
//!
//! Renders **borrowed** handles to the window's first-class Context core and
//! has zero coupling to `AgentBench`.
use super::{
    Surface,
    browser::{BrowserPane, BrowserPaneEvent},
    files_browser::{FilesBrowser, FilesBrowserEvent, collapse_breadcrumbs, path_breadcrumbs},
};
use crate::{
    app::{
        chrome::window_frame::title_bar,
        context::ContextHandles,
        fill,
        header::GitTitlebarStatus,
        panes::PaneLayout,
        sessions::{Machine, Sessions},
    },
    features::{
        cloud::{CatalogState, CloudCatalog, ScreenState},
        settings::{AdeFilesView, PreferencesStore},
    },
    localization::t as tr,
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, COMPUTER_COLORS, ComputerIdentity, ComputerMark, ComputerShape,
            Icon, MenuItem, MenuVariant, PopoverMenu, ProductIcon, tooltip,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;

/// Height of the right Context Drawer's Row 1 header, matching `theme::HEADER`
/// so it aligns flush with the window's top bar in headerless mode.
pub(in crate::app) const INSPECTOR_HEADER_HEIGHT: f32 = theme::HEADER;

/// User actions emitted by the ADE View Context Drawer.
pub(super) enum ContextDrawerEvent {
    OpenFiles,
    OpenFile(PathBuf),
    OpenScreen,
    OpenHistory,
    OpenComputerSettings,
    OpenCloudComputerSettings,
    OpenProjectSettings,
    BackUpToCloud,
    Collapse,
}

/// Active computer identity projected for Row 1 and the inline `Settings` tab.
struct ResolvedComputer {
    key: String,
    label: String,
    identity: ComputerIdentity,
    busy: bool,
    running: bool,
    hosted: bool,
    workspace_label: String,
}

/// Dedicated outer right-drawer view for `WorkspaceView::Agent` (ADE View).
pub(super) struct ContextDrawer {
    context: ContextHandles,
    files_browser: Entity<FilesBrowser>,
    browser: Entity<BrowserPane>,
    preferences: Entity<PreferencesStore>,
    sessions: Option<WeakEntity<Sessions>>,
    cloud_catalog: Option<Entity<CloudCatalog>>,
    surface: Surface,
    hosted_project: Option<String>,
    actions_menu_open: bool,
    preview_crumbs_menu_open: bool,
}

impl EventEmitter<ContextDrawerEvent> for ContextDrawer {}

impl ContextDrawer {
    pub fn new(
        context: ContextHandles,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = context.explorer.clone();
        let prefs = preferences.clone();
        let files_browser = cx.new(|cx| FilesBrowser::new(explorer, prefs, panes, cx));
        cx.subscribe(&files_browser, |_, _, event: &FilesBrowserEvent, cx| {
            let FilesBrowserEvent::OpenFile(path) = event;
            cx.emit(ContextDrawerEvent::OpenFile(path.clone()));
        })
        .detach();
        let browser = cx.new(BrowserPane::new);
        cx.subscribe(&browser, |_, _, event: &BrowserPaneEvent, cx| {
            let BrowserPaneEvent::Close = event;
            cx.emit(ContextDrawerEvent::OpenFiles);
        })
        .detach();
        cx.observe(&context.docs, |_, _, cx| cx.notify()).detach();
        cx.observe(&context.explorer.read(cx).session().clone(), |_, _, cx| {
            cx.notify()
        })
        .detach();
        cx.observe(&context.cloud_screen, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.source_control, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.host_tools, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            files_browser,
            browser,
            preferences,
            sessions: None,
            cloud_catalog: None,
            surface,
            hosted_project: None,
            actions_menu_open: false,
            preview_crumbs_menu_open: false,
        }
    }

    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.browser.update(cx, |b, cx| b.open(url, cx));
        cx.notify();
    }

    pub fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.surface != surface {
            self.surface = surface;
            self.actions_menu_open = false;
            self.preview_crumbs_menu_open = false;
            cx.notify();
        }
    }

    pub fn set_hosted_project(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        if self.hosted_project != hosted_project {
            self.hosted_project = hosted_project.clone();
            self.files_browser
                .update(cx, |fb, cx| fb.set_hosted_project(hosted_project, cx));
            cx.notify();
        }
    }

    pub fn set_sessions(
        &mut self,
        sessions: Entity<Sessions>,
        cloud_catalog: Entity<CloudCatalog>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&sessions, |_, _, cx| cx.notify()).detach();
        cx.observe(&cloud_catalog, |_, _, cx| cx.notify()).detach();
        self.sessions = Some(sessions.downgrade());
        self.cloud_catalog = Some(cloud_catalog.clone());
        self.files_browser
            .update(cx, |fb, cx| fb.set_sessions(sessions, cloud_catalog, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn files_browser(&self) -> &Entity<FilesBrowser> {
        &self.files_browser
    }

    /// Background ground for the ADE View Context Drawer: matches the editor
    /// `canvas` across every resource tab so the drawer reads as a quiet peer
    /// pane rather than a shaded sidebar.
    pub fn surface_bg(&self, cx: &App) -> Rgba {
        cx.palette().canvas
    }

    /// `Screen` is shown in the Right Sidebar only for Cloud Computers that
    /// have a Screen installed/available — never for local computers.
    fn screen_available(&self, cx: &App) -> bool {
        self.hosted_project.is_some() && self.context.cloud_screen.read(cx).entry_available(cx)
    }

    fn resolve_computer(&self, cx: &App) -> ResolvedComputer {
        let mut cloud_entries: Vec<(String, String)> = self
            .cloud_catalog
            .as_ref()
            .map(|catalog| {
                let catalog = catalog.read(cx);
                let mut list = match &catalog.state {
                    CatalogState::Ready(entries) => entries.clone(),
                    _ => Vec::new(),
                };
                list.sort_by(|a, b| {
                    let at = catalog.activity.get(&a.id).copied().or(a.updated);
                    let bt = catalog.activity.get(&b.id).copied().or(b.updated);
                    bt.cmp(&at).then_with(|| a.name.cmp(&b.name))
                });
                list.into_iter().map(|e| (e.id, e.name)).collect()
            })
            .unwrap_or_default();
        if let Some(pid) = &self.hosted_project
            && !cloud_entries.iter().any(|(id, _)| id == pid)
        {
            cloud_entries.insert(0, (pid.clone(), tr("cloud.home.location.cloud").to_owned()));
        }
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|(id, _)| id.as_str()).collect();
        let sessions_entity = self.sessions.as_ref().and_then(WeakEntity::upgrade);
        let identities = if let Some(sessions) = &sessions_entity {
            sessions
                .read(cx)
                .library()
                .resolve_computer_identities(&cloud_ids)
        } else {
            crate::app::sessions::Library::default().resolve_computer_identities(&cloud_ids)
        };
        let screen = self.context.cloud_screen.read(cx);
        let screen_working = self.screen_available(cx)
            && screen.operator().is_some()
            && screen.state(cx) == ScreenState::Running;
        let explorer_session = self.context.explorer.read(cx).session().read(cx);
        let workspace_label = explorer_session
            .switching_target()
            .or_else(|| explorer_session.preview_target())
            .and_then(|t| t.display_name())
            .or_else(|| {
                explorer_session
                    .workspace()
                    .map(|ws| ws.name().to_owned())
                    .filter(|n| !n.trim().is_empty())
            })
            .unwrap_or_else(|| tr("puppytwo.inspector.files").to_owned());

        if let Some(project_id) = &self.hosted_project {
            let identity = identities
                .get(project_id)
                .cloned()
                .unwrap_or_else(ComputerIdentity::local_default);
            let default_name = cloud_entries
                .iter()
                .find(|(id, _)| id == project_id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
            let label = identity
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(default_name);
            let machine = Machine::Cloud(project_id.clone());
            let (busy, is_live) = sessions_entity
                .as_ref()
                .map(|sessions| {
                    let s = sessions.read(cx);
                    let busy = s
                        .library()
                        .cards
                        .iter()
                        .filter(|c| c.machine == machine)
                        .any(|c| s.card_busy(c));
                    (busy, s.is_cloud_live(project_id, cx))
                })
                .unwrap_or((false, true));
            return ResolvedComputer {
                key: project_id.clone(),
                label,
                identity,
                busy,
                running: is_live || screen_working,
                hosted: true,
                workspace_label,
            };
        }

        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let local_label = local_identity
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                tr(crate::platform::conventions::Conventions::current().this_computer_label_key)
                    .to_owned()
            });
        let busy = sessions_entity
            .as_ref()
            .is_some_and(|sessions| {
                let s = sessions.read(cx);
                s.library()
                    .cards
                    .iter()
                    .filter(|c| c.machine == Machine::Local)
                    .any(|c| s.card_busy(c))
            });
        ResolvedComputer {
            key: "local".into(),
            label: local_label,
            identity: local_identity,
            busy,
            running: screen_working,
            hosted: false,
            workspace_label,
        }
    }

    fn set_computer_shape(&mut self, key: String, shape: ComputerShape, cx: &mut Context<Self>) {
        let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mut identity = self.resolve_computer(cx).identity;
        if identity.shape == shape {
            return;
        }
        identity.shape = shape;
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    fn set_computer_color(&mut self, key: String, color: u32, cx: &mut Context<Self>) {
        let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mut identity = self.resolve_computer(cx).identity;
        if identity.color == color {
            return;
        }
        identity.color = color;
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    /// Active document's workspace-relative path for the unified Row 2
    /// breadcrumb path bar above the opened preview inside `Files`.
    fn preview_relative_path(&self, cx: &App) -> Option<PathBuf> {
        let docs = self.context.docs.read(cx);
        let relative = docs
            .loading_active_pane()
            .map(|(p, _)| p)
            .or_else(|| docs.opened().map(|(_, p)| p))?;
        (!relative.as_os_str().is_empty()).then(|| relative.to_path_buf())
    }

    /// Row 1 (`v3.html` Design B, streamlined):
    /// `[ComputerMark 20px] [ComputerName] [•]   Files  Screen         ···`
    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().left;
        let computer = self.resolve_computer(cx);
        let hosted = computer.hosted;
        let git_status = if hosted {
            GitTitlebarStatus::default()
        } else {
            GitTitlebarStatus::of(self.context.source_control.read(cx))
        };
        let changes_count = git_status.conflicts + git_status.local;

        let selected_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.92)
        } else {
            t.selected
        };
        let selected_hover_bg = if t.agent_stage { t.hover } else { t.selected };
        let unselected_hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.65)
        } else {
            t.hover
        };

        let tab_pill = |id: &'static str,
                        selector: &'static str,
                        selected: bool,
                        label: String| {
            let fg = if selected { t.text } else { t.muted };
            let bg = if selected {
                selected_bg
            } else {
                theme::fade(t.hover, 0.)
            };
            let hover_bg = if selected {
                selected_hover_bg
            } else {
                unselected_hover_bg
            };
            h_flex()
                .id(id)
                .debug_selector(move || selector.into())
                .h(px(theme::control_compact()))
                .px(px(8.))
                .gap(px(4.))
                .items_center()
                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                .bg(bg)
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .font_weight(FontWeight::NORMAL)
                .text_color(fg)
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child(div().max_w(px(110.)).truncate().child(label))
        };

        let files_selected = matches!(
            self.surface,
            Surface::Files | Surface::Preview | Surface::Browser
        );
        let show_screen_tab = self.screen_available(cx);
        let screen_selected = show_screen_tab && self.surface == Surface::Screen;
        let history_selected = matches!(self.surface, Surface::Git | Surface::CloudHistory);
        let settings_selected = self.surface == Surface::ComputerSettings;
        let secondary_selected = history_selected || settings_selected;

        let files_tab = tab_pill(
            "inspector-tab-files",
            "inspector-tab-files",
            files_selected,
            tr("puppytwo.inspector.files").to_owned(),
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles)));

        let screen_tab = show_screen_tab.then(|| {
            tab_pill(
                "inspector-tab-screen",
                "inspector-tab-screen",
                screen_selected,
                tr("puppytwo.inspector.screen").to_owned(),
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenScreen)))
        });

        let history_badge = (!hosted && changes_count > 0).then(|| {
            if changes_count > 99 {
                "99+".to_owned()
            } else {
                changes_count.to_string()
            }
        });
        let history_label = if hosted {
            tr("puppytwo.inspector.history").to_owned()
        } else {
            tr("puppytwo.inspector.changes").to_owned()
        };

        let current_view = self.files_browser.read(cx).view_mode(cx);
        let computer_chip = h_flex()
            .id("inspector-computer-identity")
            .debug_selector(|| "inspector-computer-identity".into())
            .min_w(px(18.))
            .flex_shrink(1.)
            .overflow_hidden()
            .h(px(theme::control_compact()))
            .px(px(4.))
            .gap(px(6.))
            .items_center()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .cursor(theme::navigation_cursor())
            .hover(move |s| s.bg(unselected_hover_bg))
            .on_click(cx.listener(|s, _, _, cx| {
                s.files_browser.update(cx, |fb, cx| fb.go_root(cx));
                cx.emit(ContextDrawerEvent::OpenFiles);
            }))
            .child(
                div().flex_none().child(
                    ComputerMark::from_identity(&computer.identity)
                        .size(18.)
                        .busy(computer.busy, format!("drawer-computer-{}", computer.key)),
                ),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .max_w(px(140.))
                    .truncate()
                    .text_size(px(ty.content))
                    .line_height(px(ty.line_height))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(computer.label),
            )
            .when(computer.running, |d| {
                d.child(
                    div()
                        .id("inspector-computer-running-dot")
                        .size(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(t.success)
                        .tooltip(tooltip(tr("puppytwo.inspector.statusRunning"))),
                )
            });

        let more_highlighted = self.actions_menu_open || secondary_selected;
        let actions_trigger = gpui_kit::base::Button::new("inspector-computer-more")
            .debug_selector(|| "inspector-computer-more".into())
            .w(px(theme::control_compact()))
            .h(px(theme::control_compact()))
            .flex_none()
            .rounded(px(metric::SIDEBAR_ROW_RADIUS))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .when(more_highlighted, |d| d.bg(selected_bg))
            .hover(move |s| {
                s.bg(if more_highlighted {
                    selected_hover_bg
                } else {
                    unselected_hover_bg
                })
            })
            .tooltip(tooltip(tr("puppytwo.inspector.computerActions")))
            .child(
                Icon::new("ellipsis")
                    .with_size(px(15.))
                    .stroke(1.7)
                    .color(if more_highlighted { t.text } else { t.muted }),
            );

        let host = cx.weak_entity();
        let actions_menu = PopoverMenu::new("inspector-computer-more-menu")
            .anchor(Anchor::TopRight)
            .offset(px(metric::MENU_PADDING))
            .open(self.actions_menu_open)
            .on_open_change({
                let host = host.clone();
                move |opened, _, cx| {
                    let _ = host.update(cx, |s, cx| {
                        if s.actions_menu_open != *opened {
                            s.actions_menu_open = *opened;
                            cx.notify();
                        }
                    });
                }
            })
            .trigger(actions_trigger)
            .menu(move |menu, _, _| {
                let mut menu = menu
                    .variant(MenuVariant::SidebarAction)
                    .min_w(px(192.))
                    .keyboard_navigation();
                for (mode, selector, icon_name, label_key) in [
                    (
                        AdeFilesView::Grid,
                        "inspector-menu-view-grid",
                        "layout-grid",
                        "ade.files.view.icons",
                    ),
                    (
                        AdeFilesView::List,
                        "inspector-menu-view-list",
                        "list",
                        "ade.files.view.list",
                    ),
                    (
                        AdeFilesView::Tree,
                        "inspector-menu-view-tree",
                        "list-tree",
                        "ade.files.view.outline",
                    ),
                ] {
                    let host = host.clone();
                    menu = menu.item(
                        MenuItem::new(tr(label_key))
                            .selector(selector)
                            .icon(icon_name)
                            .checked(current_view == mode)
                            .on_click(move |_, cx| {
                                let _ = host.update(cx, |s, cx| {
                                    s.actions_menu_open = false;
                                    s.files_browser
                                        .update(cx, |fb, cx| fb.set_view_mode(mode, cx));
                                    cx.emit(ContextDrawerEvent::OpenFiles);
                                });
                            }),
                    );
                }
                menu = menu.separator();
                let open_history = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenHistory);
                        });
                    }
                };
                let mut history_item = MenuItem::new(history_label.clone())
                    .selector("inspector-menu-history")
                    .icon(if hosted { "history" } else { "git-branch" })
                    .checked(history_selected)
                    .on_click(open_history);
                if let Some(count) = history_badge.clone() {
                    history_item = history_item.detail(count);
                }
                let open_inline_settings = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenComputerSettings);
                        });
                    }
                };
                menu = menu
                    .item(history_item)
                    .item(
                        MenuItem::new(tr("puppytwo.inspector.settings"))
                            .selector("inspector-menu-settings")
                            .icon("settings")
                            .checked(settings_selected)
                            .on_click(open_inline_settings),
                    )
                    .separator();
                if hosted {
                    let open_cloud = {
                        let host = host.clone();
                        move |_: &mut Window, cx: &mut App| {
                            let _ = host.update(cx, |s, cx| {
                                s.actions_menu_open = false;
                                cx.emit(ContextDrawerEvent::OpenCloudComputerSettings);
                            });
                        }
                    };
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.inspector.cloudComputerSettings"))
                            .icon("monitor")
                            .on_click(open_cloud),
                    );
                } else {
                    let publish = {
                        let host = host.clone();
                        move |_: &mut Window, cx: &mut App| {
                            let _ = host.update(cx, |s, cx| {
                                s.actions_menu_open = false;
                                cx.emit(ContextDrawerEvent::BackUpToCloud);
                            });
                        }
                    };
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.inspector.publishToCloud"))
                            .product_icon(ProductIcon::Cloud)
                            .on_click(publish),
                    );
                }
                let open_project_settings = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenProjectSettings);
                        });
                    }
                };
                let collapse = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::Collapse);
                        });
                    }
                };
                menu.item(
                    MenuItem::new(tr("shell.navigation.projectSettings"))
                        .icon("sliders-horizontal")
                        .on_click(open_project_settings),
                )
                .separator()
                .item(
                    MenuItem::new(tr("puppytwo.inspector.collapse"))
                        .icon("panel-right")
                        .on_click(collapse),
                )
            });

        let hidden_header = self.preferences.read(cx).state.experimental.hidden_header;
        let spacer: AnyElement = if hidden_header {
            title_bar::drag_area("header-drag-inspector")
                .flex_1()
                .min_w_0()
                .into_any_element()
        } else {
            div().flex_1().min_w_0().into_any_element()
        };

        h_flex()
            .id("inspector-drawer-header")
            .debug_selector(|| "inspector-drawer-header".into())
            .w_full()
            .h(px(INSPECTOR_HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(10.))
            .pr(px(8.))
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(t.divider)
            .child(computer_chip)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .ml(px(4.))
                    .items_center()
                    .gap(px(2.))
                    .child(files_tab)
                    .when_some(screen_tab, |d, tab| d.child(tab)),
            )
            .child(spacer)
            .child(actions_menu)
            .into_any_element()
    }

    /// Unified 38px Row 2 breadcrumb path bar for `Surface::Preview`, matching
    /// `FilesBrowser`'s `<` `>` `[… ›] root › dir › file.md` layout without
    /// switching into a separate "Back to parent" chrome format.
    fn render_preview_path(&self, relative: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.65)
        } else {
            t.hover
        };
        let sep_color = theme::mix(t.subtle, t.border, 0.45);
        let disabled_fg = theme::mix(t.subtle, t.border, 0.5);

        let root_name = self.files_browser.read(cx).root_display_name(cx);
        let crumbs = path_breadcrumbs(&relative);
        let collapsed = collapse_breadcrumbs(&root_name, &crumbs, 3);
        let back_target = relative.clone();

        let back_btn = div()
            .id("context-preview-back")
            .debug_selector(|| "context-preview-back".into())
            .w(px(26.))
            .h(px(26.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover_bg))
            .tooltip(tooltip(tr("ade.files.back")))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.preview_crumbs_menu_open = false;
                let file = back_target.clone();
                s.files_browser
                    .update(cx, |fb, cx| fb.set_forward_file(Some(file), cx));
                cx.emit(ContextDrawerEvent::OpenFiles);
            }))
            .child(
                Icon::new("chevron-left")
                    .with_size(px(15.))
                    .stroke(1.5)
                    .color(t.muted),
            );

        let fwd_btn = div()
            .id("ade-preview-nav-forward")
            .debug_selector(|| "ade-preview-nav-forward".into())
            .w(px(26.))
            .h(px(26.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new("chevron-right")
                    .with_size(px(15.))
                    .stroke(1.5)
                    .color(disabled_fg),
            );

        let mut trail = h_flex()
            .id("ade-preview-crumbs")
            .debug_selector(|| "ade-preview-crumbs".into())
            .flex_1()
            .min_w_0()
            .ml(px(4.))
            .overflow_hidden()
            .items_center()
            .gap(px(3.));

        if !collapsed.hidden.is_empty() {
            let hidden_ancestors = collapsed.hidden;
            let host = cx.weak_entity();
            let ellipsis_trigger = gpui_kit::base::Button::new("ade-preview-crumb-ellipsis")
                .debug_selector(|| "ade-preview-crumb-ellipsis".into())
                .h(px(22.))
                .px(px(5.))
                .flex_none()
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .when(self.preview_crumbs_menu_open, |d| {
                    d.bg(hover_bg).text_color(t.text)
                })
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child("…");
            let ellipsis_menu = PopoverMenu::new("ade-preview-crumb-ellipsis-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(metric::MENU_PADDING))
                .open(self.preview_crumbs_menu_open)
                .on_open_change({
                    let host = host.clone();
                    move |opened, _, cx| {
                        let _ = host.update(cx, |s, cx| {
                            if s.preview_crumbs_menu_open != *opened {
                                s.preview_crumbs_menu_open = *opened;
                                cx.notify();
                            }
                        });
                    }
                })
                .trigger(ellipsis_trigger)
                .menu(move |menu, _, _| {
                    let mut menu = menu
                        .variant(MenuVariant::SidebarAction)
                        .min_w(px(164.))
                        .keyboard_navigation();
                    for (label, path) in &hidden_ancestors {
                        let host = host.clone();
                        let path = path.clone();
                        let selector = if path.as_os_str().is_empty() {
                            "ade-preview-crumb-menu:root".to_owned()
                        } else {
                            format!("ade-preview-crumb-menu:{}", path.to_string_lossy())
                        };
                        menu = menu.item(
                            MenuItem::new(label.clone())
                                .selector(selector)
                                .product_icon(ProductIcon::Folder)
                                .on_click(move |_, cx| {
                                    let _ = host.update(cx, |s, cx| {
                                        s.preview_crumbs_menu_open = false;
                                        s.files_browser.update(cx, |fb, cx| {
                                            fb.navigate_to_folder(path.clone(), cx);
                                        });
                                        cx.emit(ContextDrawerEvent::OpenFiles);
                                    });
                                }),
                        );
                    }
                    menu
                });
            trail = trail
                .child(ellipsis_menu)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.))
                        .text_color(sep_color)
                        .child("›"),
                );
        }

        let last_idx = collapsed.visible.len().saturating_sub(1);
        for (idx, (label, path)) in collapsed.visible.into_iter().enumerate() {
            if idx > 0 {
                trail = trail.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.))
                        .text_color(sep_color)
                        .child("›"),
                );
            }
            let is_file = idx == last_idx;
            let is_root = path.as_os_str().is_empty();
            let selector = if is_file {
                "ade-preview-crumb-file".to_owned()
            } else if is_root {
                "ade-preview-crumb:root".to_owned()
            } else {
                format!("ade-preview-crumb:{}", path.to_string_lossy())
            };
            let id = if is_file {
                ElementId::Name("ade-preview-crumb-file".into())
            } else if is_root {
                ElementId::Name("ade-preview-crumb-root".into())
            } else {
                ElementId::NamedInteger("ade-preview-crumb".into(), idx as u64)
            };
            trail = trail.child(
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .min_w(px(22.))
                    .when(is_file, |d| d.flex_shrink_0().max_w(px(180.)))
                    .when(!is_file, |d| d.flex_shrink(1.).max_w(px(140.)))
                    .truncate()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(5.))
                    .text_size(px(13.))
                    .font_weight(if is_file {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_file { t.text } else { t.muted })
                    .when(!is_file, |d| {
                        d.cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(hover_bg).text_color(t.text))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.preview_crumbs_menu_open = false;
                                s.files_browser.update(cx, |fb, cx| {
                                    fb.navigate_to_folder(path.clone(), cx);
                                });
                                cx.emit(ContextDrawerEvent::OpenFiles);
                            }))
                    })
                    .child(label),
            );
        }

        h_flex()
            .id("context-preview-bar")
            .debug_selector(|| "context-preview-bar".into())
            .w_full()
            .h(px(38.))
            .flex_shrink_0()
            .px(px(6.))
            .gap(px(2.))
            .items_center()
            .bg(t.canvas)
            .border_b_1()
            .border_color(t.divider)
            .child(back_btn)
            .child(fwd_btn)
            .child(trail)
            .into_any_element()
    }

    /// Inline `Settings` tab (`v3.html` Design B): calm key-value overview of
    /// the active computer, inline appearance selector, and quick actions.
    fn render_computer_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let computer = self.resolve_computer(cx);
        let zebra = theme::alpha(t.hover, if t.dark { 0.42 } else { 0.58 });
        let screen = self.context.cloud_screen.read(cx);
        let screen_status = if screen.entry_available(cx) {
            if screen.state(cx) == ScreenState::Running {
                tr("puppytwo.inspector.statusRunning")
            } else {
                tr("puppytwo.inspector.screenReady")
            }
        } else {
            tr("puppytwo.inspector.screenUnavailable")
        };
        let status_label = if computer.hosted {
            tr("puppytwo.inspector.statusRunning")
        } else {
            tr("puppytwo.inspector.statusThisComputer")
        };

        let kv_row = |idx: usize, key_label: &str, value: AnyElement| {
            h_flex()
                .w_full()
                .h(px(32.))
                .px(px(10.))
                .gap(px(10.))
                .items_center()
                .rounded(px(7.))
                .when(idx % 2 == 1, |d| d.bg(zebra))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(t.text)
                        .child(key_label.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(220.))
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(value),
                )
        };

        let looks_like_val = h_flex()
            .gap(px(6.))
            .items_center()
            .child(
                ComputerMark::from_identity(&computer.identity)
                    .size(16.)
                    .still(true),
            )
            .child(tr(computer.identity.shape.label_key()).to_owned())
            .into_any_element();

        let status_val = h_flex()
            .gap(px(6.))
            .items_center()
            .when(computer.running, |d| {
                d.child(div().size(px(6.)).rounded_full().bg(t.success))
            })
            .child(status_label.to_owned())
            .into_any_element();

        let can_customize = self.sessions.as_ref().and_then(WeakEntity::upgrade).is_some();
        let current_shape = computer.identity.shape;
        let current_color = computer.identity.color;
        let tile_bg = if t.dark {
            theme::alpha(t.text, 0.05)
        } else {
            theme::mix(t.sidebar, t.canvas, 0.55)
        };

        let mut appearance_section = v_flex().w_full().pt(px(12.)).px(px(10.)).gap(px(10.));
        if can_customize {
            // 4×3 Hall-of-Fame unified flat computer gallery (`v1.html` Direction B).
            let mut shape_rows = v_flex().w_full().gap(px(6.));
            for chunk in ComputerShape::ALL.chunks(4) {
                let mut row = h_flex().w_full().gap(px(6.));
                for &shape in chunk {
                    let selected = shape == current_shape;
                    let key_for_click = computer.key.clone();
                    let label = tr(shape.label_key());
                    row = row.child(
                        v_flex()
                            .id(SharedString::from(format!(
                                "inspector-shape-{}",
                                shape.id()
                            )))
                            .debug_selector(move || format!("inspector-shape-{}", shape.id()))
                            .flex_1()
                            .min_w_0()
                            .h(px(54.))
                            .px(px(4.))
                            .gap(px(4.))
                            .rounded(px(9.))
                            .bg(if selected { t.selected } else { tile_bg })
                            .border(px(if selected { 1.5 } else { 1. }))
                            .border_color(if selected {
                                t.text
                            } else {
                                theme::fade(t.border, 0.)
                            })
                            .items_center()
                            .justify_center()
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(if selected { t.selected } else { t.hover }))
                            .tooltip(tooltip(label))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.set_computer_shape(key_for_click.clone(), shape, cx);
                            }))
                            .child(
                                ComputerMark::new(shape, current_color)
                                    .size(24.)
                                    .still(true),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .line_height(px(13.))
                                    .text_color(if selected { t.text } else { t.muted })
                                    .child(label),
                            ),
                    );
                }
                shape_rows = shape_rows.child(row);
            }
            let mut swatches = h_flex().w_full().gap(px(8.)).items_center();
            for &color in &COMPUTER_COLORS {
                let selected = color == current_color;
                let key_for_click = computer.key.clone();
                swatches = swatches.child(
                    div()
                        .id(SharedString::from(format!("inspector-color-{color:x}")))
                        .size(px(20.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border(px(if selected { 1.5 } else { 0. }))
                        .border_color(t.text)
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_computer_color(key_for_click.clone(), color, cx);
                        }))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded_full()
                                .bg(theme::computer_mark_body(color, t.dark)),
                        ),
                );
            }
            appearance_section = appearance_section.child(shape_rows).child(swatches);
        }

        let primary_action = if computer.hosted {
            Button::new("inspector-settings-cloud")
                .variant(ButtonVariant::Outline)
                .icon(Icon::new("monitor").with_size(px(13.5)))
                .label(tr("puppytwo.inspector.cloudComputerSettings"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ContextDrawerEvent::OpenCloudComputerSettings);
                }))
        } else {
            Button::new("inspector-settings-publish")
                .variant(ButtonVariant::Outline)
                .icon(Icon::product(ProductIcon::Cloud).with_size(px(13.5)))
                .label(tr("puppytwo.inspector.publishToCloud"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ContextDrawerEvent::BackUpToCloud);
                }))
        };

        let project_action = Button::new("inspector-settings-project")
            .variant(ButtonVariant::Outline)
            .icon(Icon::new("sliders-horizontal").with_size(px(13.5)))
            .label(tr("shell.navigation.projectSettings"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ContextDrawerEvent::OpenProjectSettings);
            }));

        let current_view = self.files_browser.read(cx).view_mode(cx);
        let seg_bg = if t.dark {
            theme::alpha(t.hover, 0.72)
        } else {
            theme::mix(t.hover, t.sidebar, 0.5)
        };
        let mut files_view_control = h_flex()
            .id("inspector-settings-files-view")
            .p(px(2.))
            .gap(px(1.))
            .rounded(px(8.))
            .bg(seg_bg)
            .items_center();
        for (mode, id, icon_name, label_key) in [
            (
                AdeFilesView::Grid,
                "inspector-settings-view-grid",
                "layout-grid",
                "ade.files.view.icons",
            ),
            (
                AdeFilesView::List,
                "inspector-settings-view-list",
                "list",
                "ade.files.view.list",
            ),
            (
                AdeFilesView::Tree,
                "inspector-settings-view-tree",
                "list-tree",
                "ade.files.view.outline",
            ),
        ] {
            let active = current_view == mode;
            let active_bg = if t.dark { t.selected } else { t.canvas };
            files_view_control = files_view_control.child(
                h_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .h(px(22.))
                    .px(px(7.))
                    .gap(px(4.))
                    .items_center()
                    .rounded(px(6.))
                    .when(active, |d| d.bg(active_bg))
                    .cursor(theme::clickable_cursor())
                    .text_size(px(11.5))
                    .text_color(if active { t.text } else { t.muted })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.files_browser
                            .update(cx, |fb, cx| fb.set_view_mode(mode, cx));
                        cx.notify();
                    }))
                    .child(
                        Icon::new(icon_name)
                            .with_size(px(13.))
                            .stroke(1.5)
                            .color(if active { t.text } else { t.muted }),
                    )
                    .child(tr(label_key)),
            );
        }

        let mut rows = v_flex()
            .w_full()
            .px(px(8.))
            .pt(px(8.))
            .pb(px(16.))
            .child(kv_row(
                0,
                tr("puppytwo.inspector.fieldName"),
                div().truncate().child(computer.label).into_any_element(),
            ))
            .child(kv_row(
                1,
                tr("puppytwo.inspector.fieldLooksLike"),
                looks_like_val,
            ))
            .child(kv_row(
                2,
                tr("puppytwo.inspector.fieldStatus"),
                status_val,
            ))
            .child(kv_row(
                3,
                tr("puppytwo.inspector.fieldWorkspace"),
                div()
                    .truncate()
                    .child(computer.workspace_label)
                    .into_any_element(),
            ));
        let files_view_row_idx = if computer.hosted {
            rows = rows.child(kv_row(
                4,
                tr("puppytwo.inspector.screen"),
                div().truncate().child(screen_status).into_any_element(),
            ));
            5
        } else {
            4
        };
        rows = rows
            .child(kv_row(
                files_view_row_idx,
                tr("puppytwo.inspector.fieldFilesView"),
                files_view_control.into_any_element(),
            ))
            .child(appearance_section)
            .child(
                h_flex()
                    .w_full()
                    .pt(px(16.))
                    .px(px(10.))
                    .gap(px(8.))
                    .flex_wrap()
                    .child(primary_action)
                    .child(project_action),
            );

        div()
            .id("inspector-computer-settings")
            .debug_selector(|| "inspector-computer-settings".into())
            .size_full()
            .overflow_y_scroll()
            .bg(t.canvas)
            .child(rows)
            .into_any_element()
    }

    fn render_empty_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        v_flex()
            .id("inspector-empty-preview")
            .debug_selector(|| "inspector-empty-preview".into())
            .size_full()
            .bg(t.canvas)
            .items_center()
            .justify_center()
            .p(px(24.))
            .gap(px(12.))
            .child(
                Icon::new("file-text")
                    .with_size(px(24.))
                    .stroke(1.4)
                    .color(theme::alpha(t.subtle, 0.65)),
            )
            .child(
                div()
                    .max_w(px(260.))
                    .text_center()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(t.muted)
                    .child(tr("puppytwo.inspector.noOpenFile")),
            )
            .child(
                Button::new("inspector-browse-files")
                    .variant(ButtonVariant::Outline)
                    .icon(Icon::product(ProductIcon::Folder).with_size(px(13.5)))
                    .label(tr("puppytwo.inspector.browseFiles"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles))),
            )
            .into_any_element()
    }
}

impl Render for ContextDrawer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Reserve the 1px leading seam column owned by `right-sash-divider` so
        // OS-native child views inside the drawer (HTML, Whiteboard, PDF, etc.)
        // never paint over the visible vertical divider on macOS or Windows.
        let seam_inset = px(metric::PEER_DIVIDER_WIDTH);
        if self.surface == Surface::HostTools {
            return v_flex()
                .size_full()
                .pl(seam_inset)
                .bg(self.surface_bg(cx))
                .child(self.context.host_tools.clone())
                .into_any_element();
        }
        let body = match self.surface {
            Surface::Files => self.files_browser.clone().cached(fill()).into_any_element(),
            Surface::Preview => match self.preview_relative_path(cx) {
                Some(relative) => v_flex()
                    .size_full()
                    .bg(cx.palette().canvas)
                    .child(self.render_preview_path(relative, cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(self.context.editor.clone()),
                    )
                    .into_any_element(),
                None => self.render_empty_preview(cx),
            },
            Surface::Browser => self.browser.clone().into_any_element(),
            Surface::Screen => {
                if self.screen_available(cx) {
                    self.context.cloud_screen.clone().into_any_element()
                } else {
                    self.files_browser.clone().cached(fill()).into_any_element()
                }
            }
            Surface::Git => self
                .context
                .source_control
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::CloudHistory => self
                .context
                .cloud_history
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::ComputerSettings => self.render_computer_settings(cx),
            Surface::Agent | Surface::HostTools => self
                .context
                .explorer
                .clone()
                .cached(fill())
                .into_any_element(),
        };
        v_flex()
            .id("inspector-drawer")
            .debug_selector(|| "inspector-drawer".into())
            .size_full()
            .pl(seam_inset)
            .bg(self.surface_bg(cx))
            .child(self.render_header(cx))
            .child(div().relative().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }
}
