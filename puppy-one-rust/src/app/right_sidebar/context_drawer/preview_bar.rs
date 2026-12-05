//! Unified 38px Row 2 breadcrumb path bar (`<` `>` `[… ›] root › dir › file`) and
//! empty-preview placeholder for `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::{
    app::right_sidebar::files_browser::{collapse_breadcrumbs, path_breadcrumbs},
    localization::t as tr,
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, Icon, MenuItem, MenuVariant, PopoverMenu, ProductIcon, tooltip,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::{h_flex, v_flex}, component::Sizable as _};
use std::path::PathBuf;

impl ContextDrawer {
    /// Unified 38px Row 2 breadcrumb path bar for `Surface::Preview`, matching
    /// `FilesBrowser`'s `<` `>` `[… ›] root › dir › file.md` layout without
    /// switching into a separate "Back to parent" chrome format.
    pub(super) fn render_preview_path(&self, relative: PathBuf, cx: &mut Context<Self>) -> AnyElement {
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


    pub(super) fn render_empty_preview(&self, cx: &mut Context<Self>) -> AnyElement {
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
