//! Unified 38px Row 2 breadcrumb path bar (`<` `>` `[… ›] root › dir › file`) and
//! empty-preview placeholder for `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::theme::visuals;
use crate::{
    app::right_sidebar::files_browser::{
        collapse_breadcrumbs, path_breadcrumbs, root_crumb_mark, selector_path,
    },
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, Icon, MenuItem, MenuVariant, PopoverMenu, ProductIcon,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;

impl ContextDrawer {
    /// Unified Row 2 nav bar (`h(38.)`, `<` `>` + `›` breadcrumb path) matching
    /// `FilesBrowser::render_toolbar` pixel-for-pixel so opening an MD, image, or
    /// any file never morphs the header path format into a separate back bar.
    pub(super) fn render_preview(&self, relative: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        use crate::documents::SaveStatus;
        use po_ui_templates::surface::{Region, Slot};
        let t = cx.palette();
        let ty = theme::ty();
        let colors = t.drawer_colors();
        let hover_bg = colors.hover;
        let sep_color = colors.separator;
        let disabled_fg = colors.disabled;

        let back_target = relative.clone();
        let back_btn = div()
            .id("context-preview-back")
            .debug_selector(|| "context-preview-back".into())
            .w(px(drawer_metrics.controls.button))
            .h(px(drawer_metrics.controls.button))
            .flex_none()
            .rounded(px(visuals::corners().field))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.preview_crumbs_menu_open = false;
                let file = back_target.clone();
                s.files_browser
                    .update(cx, |fb, cx| fb.set_forward_file(Some(file), cx));
                cx.emit(ContextDrawerEvent::OpenFiles);
            }))
            .child(
                Icon::new("chevron-left")
                    .with_size(px(drawer_metrics.controls.icon))
                    .stroke(drawer_metrics.lines.icon)
                    .color(t.muted),
            );

        let fwd_btn = div()
            .id("context-preview-forward")
            .debug_selector(|| "context-preview-forward".into())
            .w(px(drawer_metrics.controls.button))
            .h(px(drawer_metrics.controls.button))
            .flex_none()
            .rounded(px(visuals::corners().field))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new("chevron-right")
                    .with_size(px(drawer_metrics.controls.icon))
                    .stroke(drawer_metrics.lines.icon)
                    .color(disabled_fg),
            );

        let root_name = self.files_browser.read(cx).root_display_name(cx);
        let quiet_root = self.files_browser.read(cx).root_repeats_header(cx);
        let crumbs = path_breadcrumbs(&relative);
        let collapsed = collapse_breadcrumbs(&root_name, &crumbs, 3);

        let mut trail = h_flex()
            .id("context-preview-crumbs")
            .debug_selector(|| "context-preview-crumbs".into())
            .flex_1()
            .min_w_0()
            .ml(px(visuals::spacing().tight))
            .overflow_hidden()
            .items_center()
            .gap(px(visuals::spacing().mark));

        if !collapsed.hidden.is_empty() {
            let hidden_ancestors = collapsed.hidden;
            let host = cx.weak_entity();
            let ellipsis_trigger = gpui_kit::base::Button::new("context-preview-crumb-ellipsis")
                .debug_selector(|| "context-preview-crumb-ellipsis".into())
                .h(px(drawer_metrics.controls.compact))
                .px(px(visuals::spacing().compact))
                .flex_none()
                .rounded(px(visuals::corners().control))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(ty.left.content))
                .line_height(px(ty.left.line_height))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .when(self.preview_crumbs_menu_open, |d| {
                    d.bg(hover_bg).text_color(t.text)
                })
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child("…");
            let ellipsis_menu = PopoverMenu::new("context-preview-crumb-ellipsis-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(visuals::spacing().tight))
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
                        .min_w(px(drawer_metrics.widths.crumb_menu))
                        .keyboard_navigation();
                    for (label, path) in &hidden_ancestors {
                        let host = host.clone();
                        let path = path.clone();
                        let selector = if path.as_os_str().is_empty() {
                            "ade-files-crumb-menu:root".to_owned()
                        } else {
                            format!("ade-files-crumb-menu:{}", selector_path(&path))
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
            trail = trail.child(ellipsis_menu).child(
                div()
                    .flex_shrink_0()
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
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
                        .text_size(px(ty.left.content))
                        .line_height(px(ty.left.line_height))
                        .text_color(sep_color)
                        .child("›"),
                );
            }
            let is_here = idx == last_idx;
            let is_root = path.as_os_str().is_empty();
            let selector = if is_root {
                "ade-files-crumb:root".to_owned()
            } else {
                format!("ade-files-crumb:{}", selector_path(&path))
            };
            let id = if is_root {
                ElementId::Name("context-preview-crumb-root".into())
            } else {
                ElementId::NamedInteger("context-preview-crumb".into(), idx as u64)
            };
            let house = is_root && quiet_root;
            let mut seg = div()
                .id(id)
                .debug_selector(move || selector.clone())
                .when(house, |d| d.group("context-preview-crumb-root"))
                .min_w(px(drawer_metrics.controls.compact))
                .when(is_here, |d| {
                    d.flex_shrink_0()
                        .max_w(px(drawer_metrics.widths.preview_name))
                })
                .when(!is_here, |d| {
                    d.flex_shrink(1.).max_w(px(drawer_metrics.widths.crumb))
                })
                .truncate()
                .px(px(visuals::spacing().compact))
                .py(px(visuals::spacing().stroke))
                .rounded(px(visuals::corners().control))
                .text_size(px(ty.left.content))
                .line_height(px(ty.left.line_height))
                .font_weight(if is_here {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_here { t.text } else { t.muted });
            if !is_here {
                seg = seg
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg).text_color(t.text))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.preview_crumbs_menu_open = false;
                        s.files_browser.update(cx, |fb, cx| {
                            fb.navigate_to_folder(path.clone(), cx);
                        });
                        cx.emit(ContextDrawerEvent::OpenFiles);
                    }));
            }
            trail = trail.child(seg.child(if house {
                root_crumb_mark("context-preview-crumb-root", label, t.muted, t.text)
            } else {
                label.into_any_element()
            }));
        }

        let skin = self.files_browser.read(cx).skin.clone();
        let editor = self.context.editor.clone().into_any_element();
        if skin.custom(Region::Preview).is_some() {
            let mut items = vec![
                (Slot::Back, back_btn.into_any_element()),
                (Slot::Forward, fwd_btn.into_any_element()),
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
            .child(back_btn)
            .child(fwd_btn)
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
