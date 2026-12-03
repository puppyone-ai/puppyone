//! Outer right-sidebar Context Drawer for ADE View (`WorkspaceView::Agent`).
//!
//! Top-level navigation exposes the computer's three core resources side by side:
//! **`Files` | `Screen` | `History`**.
//! - **Files**: browses the workspace file tree (`Explorer`) and drills into an
//!   opened document (`EditorArea`) with a compact back-to-files bar rather than
//!   adding a separate top-level tab.
//! - **Screen**: embeds the live Cloud Computer / local Computer Mode desktop
//!   (`CloudScreen`) side-by-side with `AgentBench`, or shows a quiet setup cue
//!   when the current folder has no live desktop screen.
//! - **History**: unified version & change timeline (`CloudHistory` for hosted
//!   Cloud projects, Git `SourceControl` for local folders).
//!
//! Renders **borrowed** handles to the window's first-class Context core and
//! has zero coupling to `AgentBench`.
use super::Surface;
use crate::{
    app::{
        chrome::window_frame::title_bar,
        context::ContextHandles,
        fill,
        header::GitTitlebarStatus,
    },
    features::{cloud::ScreenState, settings::PreferencesStore},
    localization::t as tr,
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Icon, IconButton, ProductIcon},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

/// Height of the right Context Drawer's top resource-tab bar, matching
/// `theme::HEADER` so it aligns flush with the window's top bar in headerless mode.
pub(in crate::app) const INSPECTOR_HEADER_HEIGHT: f32 = theme::HEADER;

/// User actions emitted by the ADE View Context Drawer.
pub(super) enum ContextDrawerEvent {
    OpenFiles,
    OpenScreen,
    OpenHistory,
    OpenCloudComputerSettings,
    BackUpToCloud,
    Collapse,
}

/// Dedicated outer right-drawer view for `WorkspaceView::Agent` (ADE View).
pub(super) struct ContextDrawer {
    context: ContextHandles,
    preferences: Entity<PreferencesStore>,
    surface: Surface,
    hosted_project: Option<String>,
}

impl EventEmitter<ContextDrawerEvent> for ContextDrawer {}

impl ContextDrawer {
    pub fn new(
        context: ContextHandles,
        preferences: Entity<PreferencesStore>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&context.docs, |_, _, cx| cx.notify()).detach();
        cx.observe(&context.cloud_screen, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.source_control, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.host_tools, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            preferences,
            surface,
            hosted_project: None,
        }
    }

    pub fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.surface != surface {
            self.surface = surface;
            cx.notify();
        }
    }

    pub fn set_hosted_project(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        if self.hosted_project != hosted_project {
            self.hosted_project = hosted_project;
            cx.notify();
        }
    }

    /// Background ground for the ADE View Context Drawer: matches the editor
    /// `canvas` across every resource tab so the drawer reads as a quiet peer
    /// pane rather than a shaded sidebar.
    pub fn surface_bg(&self, cx: &App) -> Rgba {
        cx.palette().canvas
    }

    /// Workspace-relative path of the active document split into optional
    /// parent segments (`"docs / guide / "`) and filename (`"README.md"`).
    fn preview_path(&self, cx: &App) -> Option<(Option<String>, String)> {
        let docs = self.context.docs.read(cx);
        let relative = docs
            .loading_active_pane()
            .map(|(p, _)| p)
            .or_else(|| docs.opened().map(|(_, p)| p))?;
        let name = relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| relative.to_string_lossy().into_owned());
        if name.is_empty() {
            return None;
        }
        let parent = relative
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| {
                let joined = p
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" / ");
                format!("{joined} / ")
            });
        Some((parent, name))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().left;
        let hosted = self.hosted_project.is_some();
        let screen = self.context.cloud_screen.read(cx);
        let screen_working = screen.entry_available(cx)
            && screen.operator().is_some()
            && screen.state(cx) == ScreenState::Running;
        let git_status = if hosted {
            GitTitlebarStatus::default()
        } else {
            GitTitlebarStatus::of(self.context.source_control.read(cx))
        };
        let changes_count = git_status.conflicts + git_status.local;

        // Matches left-sidebar `SidebarRow` (`RowVariant::Nav` in ADE View):
        // identical type scale (`ty().left`), weight, corner radius, and quiet
        // selected/hover fill.
        let selected_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.86)
        } else {
            t.selected
        };
        let selected_hover_bg = if t.agent_stage { t.hover } else { t.selected };
        let unselected_hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.6)
        } else {
            t.hover
        };

        let tab_pill = |id: &'static str,
                        selector: &'static str,
                        selected: bool,
                        icon: AnyElement,
                        label: String,
                        dot: Option<Rgba>,
                        badge: Option<String>| {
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
                .h(px(theme::control()))
                .px(px(9.))
                .gap(px(6.))
                .items_center()
                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                .bg(bg)
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .font_weight(FontWeight::NORMAL)
                .text_color(fg)
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child(icon)
                .child(div().max_w(px(120.)).truncate().child(label))
                .when_some(dot, |d, color| {
                    d.child(div().size(px(6.)).flex_none().rounded_full().bg(color))
                })
                .when_some(badge, |d, count| {
                    d.child(
                        div()
                            .px(px(4.))
                            .rounded(px(4.))
                            .bg(theme::alpha(t.warning, 0.16))
                            .text_size(px(10.5))
                            .text_color(theme::tint(t.warning, 0.85))
                            .child(count),
                    )
                })
        };

        let files_selected = matches!(self.surface, Surface::Files | Surface::Preview);
        let screen_selected = self.surface == Surface::Screen;
        let history_selected = matches!(self.surface, Surface::Git | Surface::CloudHistory);

        let files_tab = tab_pill(
            "inspector-tab-files",
            "inspector-tab-files",
            files_selected,
            Icon::product(ProductIcon::Folder)
                .with_size(px(14.))
                .stroke(1.65)
                .color(if files_selected { t.text } else { t.muted })
                .into_any_element(),
            tr("puppytwo.inspector.files").to_owned(),
            None,
            None,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles)));

        let screen_tab = tab_pill(
            "inspector-tab-screen",
            "inspector-tab-screen",
            screen_selected,
            Icon::new("monitor")
                .with_size(px(14.))
                .stroke(1.65)
                .color(if screen_selected { t.text } else { t.muted })
                .into_any_element(),
            tr("puppytwo.inspector.screen").to_owned(),
            screen_working.then_some(t.success),
            None,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenScreen)));

        let history_badge = (!hosted && changes_count > 0).then(|| {
            if changes_count > 99 {
                "99+".to_owned()
            } else {
                changes_count.to_string()
            }
        });
        let (secondary_icon, secondary_label) = if hosted {
            ("history", tr("puppytwo.inspector.history").to_owned())
        } else {
            ("version-control", tr("puppytwo.inspector.changes").to_owned())
        };
        let history_tab = tab_pill(
            "inspector-tab-changes",
            "inspector-tab-changes",
            history_selected,
            Icon::new(secondary_icon)
                .with_size(px(14.))
                .stroke(1.65)
                .color(if history_selected { t.text } else { t.muted })
                .into_any_element(),
            secondary_label,
            None,
            history_badge,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenHistory)));

        let hidden_header = self.preferences.read(cx).state.experimental.hidden_header;
        let spacer: AnyElement = if hidden_header {
            title_bar::drag_area("header-drag-inspector")
                .flex_1()
                .min_w(px(8.))
                .into_any_element()
        } else {
            div().flex_1().min_w(px(8.)).into_any_element()
        };
        h_flex()
            .id("inspector-drawer-header")
            .debug_selector(|| "inspector-drawer-header".into())
            .w_full()
            .h(px(INSPECTOR_HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(10.))
            .pr(px(if hidden_header {
                metric::TITLEBAR_CONTENT_END
            } else {
                10.
            }))
            .items_center()
            .gap(px(4.))
            .child(
                h_flex()
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .items_center()
                    .gap(px(2.))
                    .child(files_tab)
                    .child(screen_tab),
            )
            .child(spacer)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .child(history_tab)
                    .when(hidden_header, |d| {
                        d.child(
                            IconButton::new("toggle-right-sidebar", "panel-right")
                                .debug_selector(|| "toggle-right-sidebar".into())
                                .label(tr("puppytwo.inspector.collapse"))
                                .w(px(theme::control()))
                                .rounded(px(metric::TOOLBAR_ACTION_RADIUS))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(ContextDrawerEvent::Collapse)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Quiet, borderless inline path caption above an opened document inside
    /// `Files` (no second header bar or divider); clicking returns to the tree.
    fn render_preview_path(
        &self,
        parent: Option<String>,
        filename: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().ui;
        h_flex()
            .id("context-preview-bar")
            .debug_selector(|| "context-preview-bar".into())
            .w_full()
            .flex_shrink_0()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(2.))
            .items_center()
            .bg(t.canvas)
            .child(
                h_flex()
                    .id("context-preview-back")
                    .group("context-preview-back")
                    .debug_selector(|| "context-preview-back".into())
                    .min_w_0()
                    .max_w_full()
                    .gap(px(4.))
                    .items_center()
                    .text_size(px(ty.caption))
                    .line_height(px(16.))
                    .cursor(theme::navigation_cursor())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles)))
                    .child(
                        Icon::new("chevron-left")
                            .with_size(px(12.))
                            .stroke(1.6)
                            .color(t.subtle),
                    )
                    .when_some(parent, |d, prefix| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(t.subtle)
                                .group_hover("context-preview-back", move |s| s.text_color(t.text))
                                .child(prefix),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(t.muted)
                            .group_hover("context-preview-back", move |s| s.text_color(t.text))
                            .child(filename),
                    ),
            )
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
            .child(Icon::new("file-text").with_size(px(24.)).stroke(1.4).color(theme::alpha(t.subtle, 0.65)))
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

    fn render_empty_screen(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let action_button = if self.hosted_project.is_some() {
            Button::new("context-screen-settings")
                .variant(ButtonVariant::Outline)
                .icon(Icon::new("monitor").with_size(px(13.5)))
                .label(tr("puppytwo.inspector.cloudComputerSettings"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenCloudComputerSettings)))
        } else {
            Button::new("context-screen-publish")
                .variant(ButtonVariant::Outline)
                .icon(Icon::product(ProductIcon::Cloud).with_size(px(13.5)))
                .label(tr("puppytwo.inspector.publishToCloud"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::BackUpToCloud)))
        };
        v_flex()
            .id("context-screen-empty")
            .debug_selector(|| "context-screen-empty".into())
            .size_full()
            .bg(t.canvas)
            .items_center()
            .justify_center()
            .p(px(24.))
            .gap(px(10.))
            .child(Icon::new("monitor").with_size(px(24.)).stroke(1.4).color(theme::alpha(t.subtle, 0.65)))
            .child(div().text_center().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(tr("puppytwo.inspector.screenEmptyTitle")))
            .child(div().max_w(px(270.)).text_center().text_size(px(12.5)).line_height(px(18.5)).text_color(t.muted).child(tr("puppytwo.inspector.screenEmptyDetail")))
            .child(div().pt(px(4.)).child(action_button))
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
            Surface::Files => self.context.explorer.clone().cached(fill()).into_any_element(),
            Surface::Preview => match self.preview_path(cx) {
                Some((parent, filename)) => v_flex()
                    .size_full()
                    .bg(cx.palette().canvas)
                    .child(self.render_preview_path(parent, filename, cx))
                    .child(div().relative().flex_1().min_h_0().w_full().child(self.context.editor.clone()))
                    .into_any_element(),
                None => self.render_empty_preview(cx),
            },
            Surface::Screen => {
                if self.context.cloud_screen.read(cx).entry_available(cx) {
                    self.context.cloud_screen.clone().into_any_element()
                } else {
                    self.render_empty_screen(cx)
                }
            }
            Surface::Git => self.context.source_control.clone().cached(fill()).into_any_element(),
            Surface::CloudHistory => self.context.cloud_history.clone().cached(fill()).into_any_element(),
            Surface::Agent | Surface::HostTools => self.context.explorer.clone().cached(fill()).into_any_element(),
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
