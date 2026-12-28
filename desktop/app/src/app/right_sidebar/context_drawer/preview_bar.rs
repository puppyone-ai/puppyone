//! File preview and its navigation back to the folder browser.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::theme::visuals;
use crate::{
    app::right_sidebar::files_browser::{PathAction, PathSurface, file_control},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Icon, ProductIcon},
    },
    workspace::files_browser::path_breadcrumbs,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;

impl ContextDrawer {
    pub(super) fn preview_navigation(back_target: PathBuf, cx: &Context<Self>) -> [AnyElement; 2] {
        let back_btn = file_control(
            "context-preview-back",
            "chevron-left",
            tr("ade.files.back"),
            true,
            false,
            cx,
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.preview_crumbs_menu_open = false;
            s.files_browser.update(cx, |fb, cx| {
                fb.set_forward_file(Some(back_target.clone()), cx)
            });
            cx.emit(ContextDrawerEvent::OpenFiles);
        }));
        let fwd_btn = file_control(
            "context-preview-forward",
            "chevron-right",
            tr("ade.files.forward"),
            false,
            false,
            cx,
        );
        [back_btn.into_any_element(), fwd_btn.into_any_element()]
    }

    pub(super) fn preview_in_header(&self, cx: &App) -> bool {
        let files = self.files_browser.read(cx);
        files.search_in_header()
            && files
                .skin
                .custom(po_ui_templates::surface::Region::Preview)
                .is_none()
    }

    pub(super) fn render_preview(&self, relative: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        use crate::documents::SaveStatus;
        use po_ui_templates::surface::{Region, Slot};
        let t = cx.palette();
        let host = cx.weak_entity();
        let files = self.files_browser.read(cx);
        let trail = files.path_trail(
            &files.root_display_name(cx),
            &path_breadcrumbs(&relative),
            PathSurface::Preview,
            self.preview_crumbs_menu_open,
            cx,
            move |action, cx| {
                let _ = host.update(cx, |s, cx| match action {
                    PathAction::Menu(open) => {
                        s.preview_crumbs_menu_open = open;
                        cx.notify();
                    }
                    PathAction::Folder(path) => {
                        s.preview_crumbs_menu_open = false;
                        s.files_browser
                            .update(cx, |fb, cx| fb.navigate_to_folder(path, cx));
                        cx.emit(ContextDrawerEvent::OpenFiles);
                    }
                });
            },
        );
        let skin = files.skin.clone();
        let editor = self.context.editor.clone().into_any_element();
        if skin.custom(Region::Preview).is_some() {
            let [back, forward] = Self::preview_navigation(relative.clone(), cx);
            let mut items = vec![
                (Slot::Back, back),
                (Slot::Forward, forward),
                (Slot::Breadcrumb, trail.into_any_element()),
                (
                    Slot::FileName,
                    div()
                        .truncate()
                        .child(
                            relative
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        )
                        .into_any_element(),
                ),
                (Slot::EditorViewport, editor),
            ];
            let docs = self.context.docs.read(cx);
            if docs.loading_active_pane().is_none()
                && let Some(f) = docs.slot(docs.active_slot())
            {
                let key = match f.save_status() {
                    SaveStatus::Clean => None,
                    SaveStatus::Saving => Some("editor.save.saving"),
                    SaveStatus::Saved => Some("editor.save.saved"),
                    SaveStatus::Failed => Some("editor.save.failed"),
                };
                if let Some(key) = key {
                    items.push((Slot::SaveStatus, div().child(tr(key)).into_any_element()));
                }
            }
            return skin
                .page(Region::Preview, items)
                .debug_selector(|| "context-preview-bar".into())
                .into_any_element();
        }
        let bar = h_flex()
            .id("context-preview-bar")
            .debug_selector(|| "context-preview-bar".into())
            .w_full()
            .h(px(drawer_metrics.files.toolbar))
            .flex_shrink_0()
            .px(px(visuals::spacing().inline))
            .gap(px(visuals::spacing().micro))
            .items_center()
            .bg(t.sidebar)
            .when(!self.preview_in_header(cx), |bar| {
                bar.children(Self::preview_navigation(relative, cx))
            })
            .child(trail);
        v_flex()
            .size_full()
            .bg(t.sidebar)
            .child(bar)
            .child(div().relative().flex_1().min_h_0().w_full().child(editor))
            .into_any_element()
    }

    pub(super) fn render_empty_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty();
        let placeholder = v_flex()
            .id("inspector-empty-preview")
            .debug_selector(|| "inspector-empty-preview".into())
            .size_full()
            .bg(t.sidebar)
            .items_center()
            .justify_center()
            .p(px(visuals::spacing().outer))
            .gap(px(visuals::spacing().section))
            .child(
                Icon::new("file-text")
                    .with_size(px(drawer_metrics.files.empty_icon))
                    .stroke(drawer_metrics.lines.empty)
                    .color(t.drawer_colors().missing),
            )
            .child(
                div()
                    .max_w(px(drawer_metrics.widths.preview_hint))
                    .text_center()
                    .text_size(px(ty.right.meta))
                    .line_height(px(ty.right.meta_line_height))
                    .text_color(t.muted)
                    .child(tr("puppytwo.inspector.noOpenFile")),
            )
            .child(
                Button::new("inspector-browse-files")
                    .variant(ButtonVariant::Outline)
                    .icon(
                        Icon::product(ProductIcon::Folder)
                            .with_size(px(drawer_metrics.controls.action_icon)),
                    )
                    .label(tr("puppytwo.inspector.browseFiles"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles))),
            )
            .into_any_element();
        let skin = self.files_browser.read(cx).skin.clone();
        if skin
            .custom(po_ui_templates::surface::Region::Preview)
            .is_none()
        {
            return placeholder;
        }
        use po_ui_templates::surface::{Region, Slot};
        let back = Button::new("context-preview-back")
            .label(tr("puppytwo.inspector.files"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenFiles)))
            .into_any_element();
        skin.page(
            Region::Preview,
            [(Slot::Back, back), (Slot::EditorViewport, placeholder)],
        )
        .into_any_element()
    }
}
