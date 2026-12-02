//! Outer right-sidebar Context Drawer for `WorkspaceView::Agent`
//! (`Files | Preview | Changes / History`, plus `HostTools`).
//!
//! Renders borrowed handles to the window's first-class Context core
//! (`Explorer`, `EditorArea`, `DocumentSession`, `SourceControl`,
//! `CloudHistory`, `HostTools`). Has zero coupling to `AgentBench`.
use super::Surface;
use crate::{
    app::{
        chrome::window_frame::title_bar,
        context::ContextHandles,
        fill,
        header::GitTitlebarStatus,
    },
    features::settings::PreferencesStore,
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

/// Height of the right Context Drawer's top tab bar, matching `theme::HEADER`
/// so it aligns flush with the window's top bar in headerless mode.
pub(in crate::app) const INSPECTOR_HEADER_HEIGHT: f32 = theme::HEADER;

/// User actions emitted by the Agent-view Context Drawer header and empty state.
pub(super) enum ContextDrawerEvent {
    OpenFiles,
    OpenPreview,
    OpenChangesOrHistory,
    Collapse,
}

/// Dedicated outer right-drawer view for `WorkspaceView::Agent`.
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

    /// Background ground matching the drawer's active Context surface
    /// (canvas for Preview, auxiliary ground for Files / Changes).
    pub fn surface_bg(&self, cx: &App) -> Rgba {
        let t = cx.palette();
        if self.surface == Surface::Preview {
            t.canvas
        } else {
            t.auxiliary()
        }
    }

    fn preview_filename(&self, cx: &App) -> Option<String> {
        let docs = self.context.docs.read(cx);
        let relative = docs
            .loading_active_pane()
            .map(|(p, _)| p)
            .or_else(|| docs.opened().map(|(_, p)| p))?;
        let name = relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| relative.to_string_lossy().into_owned());
        (!name.is_empty()).then_some(name)
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().header;
        let hosted = self.hosted_project.is_some();
        let preview_name = self.preview_filename(cx);
        let git_status = if hosted {
            GitTitlebarStatus::default()
        } else {
            GitTitlebarStatus::of(self.context.source_control.read(cx))
        };
        let changes_count = git_status.conflicts + git_status.local;

        let tab_pill = |id: &'static str,
                        selector: &'static str,
                        selected: bool,
                        icon: AnyElement,
                        label: String,
                        badge: Option<String>| {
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
                .h(px(26.))
                .px(px(8.))
                .gap(px(5.))
                .items_center()
                .rounded(px(7.))
                .bg(bg)
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .text_color(fg)
                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child(icon)
                .child(div().max_w(px(120.)).truncate().child(label))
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

        let files_selected = self.surface == Surface::Files;
        let preview_selected = self.surface == Surface::Preview;
        let changes_selected = matches!(self.surface, Surface::Git | Surface::CloudHistory);

        let files_tab = tab_pill(
            "inspector-tab-files",
            "inspector-tab-files",
            files_selected,
            Icon::product(ProductIcon::Folder)
                .with_size(px(13.))
                .stroke(1.65)
                .color(if files_selected { t.text } else { t.muted })
                .into_any_element(),
            tr("puppytwo.inspector.files").to_owned(),
            None,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles)));

        let preview_tab = tab_pill(
            "inspector-tab-preview",
            "inspector-tab-preview",
            preview_selected,
            Icon::new("file-text")
                .with_size(px(13.))
                .stroke(1.7)
                .color(if preview_selected { t.text } else { t.muted })
                .into_any_element(),
            preview_name.unwrap_or_else(|| tr("puppytwo.inspector.preview").to_owned()),
            None,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenPreview)));

        let changes_label = if hosted {
            tr("puppytwo.inspector.history").to_owned()
        } else {
            tr("puppytwo.inspector.changes").to_owned()
        };
        let changes_icon = if hosted { "history" } else { "version-control" };
        let changes_badge = (!hosted && changes_count > 0).then(|| {
            if changes_count > 99 {
                "99+".to_owned()
            } else {
                changes_count.to_string()
            }
        });
        let changes_tab = tab_pill(
            "inspector-tab-changes",
            "inspector-tab-changes",
            changes_selected,
            Icon::new(changes_icon)
                .with_size(px(13.))
                .stroke(1.7)
                .color(if changes_selected { t.text } else { t.muted })
                .into_any_element(),
            changes_label,
            changes_badge,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenChangesOrHistory)));

        let hidden_header = self.preferences.read(cx).state.experimental.hidden_header;
        h_flex()
            .id("inspector-drawer-header")
            .debug_selector(|| "inspector-drawer-header".into())
            .w_full()
            .h(px(INSPECTOR_HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(8.))
            .pr(px(metric::TITLEBAR_CONTENT_END))
            .border_b_1()
            .border_color(t.sidebar_divider)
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
                    .child(preview_tab)
                    .child(changes_tab),
            )
            .when(hidden_header, |d| {
                d.child(
                    title_bar::drag_area("header-drag-inspector")
                        .flex_1()
                        .min_w(px(8.)),
                )
                .child(
                    IconButton::new("toggle-right-sidebar", "panel-right")
                        .debug_selector(|| "toggle-right-sidebar".into())
                        .label(tr("puppytwo.inspector.collapse"))
                        .w(px(theme::control()))
                        .rounded(px(metric::TOOLBAR_ACTION_RADIUS))
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::Collapse)),
                        ),
                )
            })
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
        if self.surface == Surface::HostTools {
            return v_flex()
                .size_full()
                .bg(cx.palette().auxiliary())
                .child(self.context.host_tools.clone())
                .into_any_element();
        }
        let has_preview = self.preview_filename(cx).is_some();
        let body = match self.surface {
            Surface::Files => self
                .context
                .explorer
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::Preview => {
                if has_preview {
                    self.context.editor.clone().into_any_element()
                } else {
                    self.render_empty_preview(cx)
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
            .bg(self.surface_bg(cx))
            .child(self.render_header(cx))
            .child(div().relative().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }
}
