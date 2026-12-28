//! The folder and preview paths share their metrics, overflow and hit targets.
use super::{
    FilesBrowser, root_crumb_mark,
    state::{collapse_breadcrumbs, selector_path},
};
use crate::{
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{
            MenuItem, MenuVariant, PopoverMenu, ProductIcon, text_exceeds_width, tooltip,
        },
        layout::with_bounds,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use std::{path::PathBuf, rc::Rc};

pub(in crate::app::right_sidebar) enum PathAction {
    Menu(bool),
    Folder(PathBuf),
}

#[derive(Clone, Copy)]
pub(in crate::app::right_sidebar) enum PathSurface {
    Folder,
    Preview,
}

impl FilesBrowser {
    pub(in crate::app::right_sidebar) fn path_trail(
        &self,
        root: &str,
        crumbs: &[(String, PathBuf)],
        surface: PathSurface,
        open: bool,
        cx: &App,
        handle: impl Fn(PathAction, &mut App) + 'static,
    ) -> Stateful<Div> {
        let t = cx.palette();
        let ty = theme::ty();
        let (size, line) = self
            .skin
            .resolve_drawer()
            .reading
            .map(|reading| reading.at(theme::scale().index()))
            .map_or((ty.left.content, ty.left.line_height), |d| {
                (d.list_name, d.list_line_height)
            });
        let metrics = visuals::drawer();
        let spacing = visuals::spacing();
        let radius = visuals::corners().control;
        let colors = t.drawer_colors();
        let quiet_root = self.root_repeats_header(cx);
        let (trail_id, root_id, more_id, name_limit) = match surface {
            PathSurface::Folder => (
                "ade-files-crumbs",
                "ade-files-crumb-root",
                "ade-files-crumb-ellipsis",
                metrics.widths.file_name,
            ),
            PathSurface::Preview => (
                "context-preview-crumbs",
                "context-preview-crumb-root",
                "context-preview-crumb-ellipsis",
                metrics.widths.preview_name,
            ),
        };
        let mut path = collapse_breadcrumbs(root, crumbs, 3);
        let handle = Rc::new(handle);
        let height = (line + 2. * spacing.stroke).max(metrics.controls.compact);
        h_flex()
            .id(trail_id)
            .debug_selector(move || trail_id.into())
            .flex_1()
            .min_w_0()
            .h(px(height))
            .ml(px(spacing.tight))
            .overflow_hidden()
            .child(
                with_bounds("path-width", move |bounds, window, _| {
                    let width = f32::from(bounds.size.width);
                    let sep = (size * 0.6).ceil();
                    let step = metrics.controls.compact + sep + 2. * spacing.mark;
                    let mut ancestors =
                        path.visible.len().saturating_sub(1) + usize::from(!path.hidden.is_empty());
                    // Reserve at least a few readable characters per ancestor. If a long
                    // filename would leave only ellipses, put those folders in one menu.
                    let parent_width = (3. * size).max(metrics.controls.compact);
                    let remaining =
                        width - ancestors as f32 * (parent_width + sep + 2. * spacing.mark);
                    if ancestors > 1
                        && remaining < name_limit
                        && (remaining < 4. * size
                            || path.visible.last().is_some_and(|(name, _)| {
                                text_exceeds_width(
                                    name,
                                    size,
                                    remaining - 2. * spacing.compact,
                                    window,
                                )
                            }))
                    {
                        let last = path.visible.len() - 1;
                        path.hidden.extend(path.visible.drain(..last));
                        ancestors = 1;
                    }
                    let leaf_width = (width - ancestors as f32 * step).max(0.).min(name_limit);
                    let mut row = h_flex()
                        .size_full()
                        .items_center()
                        .gap(px(spacing.mark))
                        .text_size(px(size))
                        .line_height(px(line));
                    let separator = || {
                        div()
                            .flex_none()
                            .w(px(sep))
                            .text_center()
                            .text_color(colors.separator)
                            .child("›")
                    };
                    if !path.hidden.is_empty() {
                        let trigger = gpui_kit::base::Button::new(more_id)
                            .debug_selector(move || more_id.into())
                            .size(px(metrics.controls.compact))
                            .flex_none()
                            .rounded(px(radius))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(size))
                            .line_height(px(line))
                            .text_color(t.muted)
                            .cursor(theme::clickable_cursor())
                            .when(open, |d| d.bg(colors.hover).text_color(t.text))
                            .hover(move |s| s.bg(colors.hover).text_color(t.text))
                            .child("…");
                        let toggle = handle.clone();
                        let choose = handle.clone();
                        let menu = PopoverMenu::new(SharedString::from(format!("{more_id}-menu")))
                            .flex_none()
                            .anchor(Anchor::TopLeft)
                            .offset(px(spacing.tight))
                            .open(open)
                            .on_open_change(move |value, _, cx| {
                                toggle(PathAction::Menu(*value), cx)
                            })
                            .trigger(trigger)
                            .menu(move |menu, _, _| {
                                let mut menu = menu
                                    .variant(MenuVariant::SidebarAction)
                                    .min_w(px(metrics.widths.crumb_menu))
                                    .keyboard_navigation();
                                for (label, folder) in path.hidden {
                                    let choose = choose.clone();
                                    menu = menu.item(
                                        MenuItem::new(label)
                                            .selector(format!(
                                                "ade-files-crumb-menu:{}",
                                                key(&folder)
                                            ))
                                            .product_icon(ProductIcon::Folder)
                                            .on_click(move |_, cx| {
                                                choose(PathAction::Folder(folder.clone()), cx)
                                            }),
                                    );
                                }
                                menu
                            });
                        row = row.child(menu).child(separator());
                    }
                    let count = path.visible.len();
                    for (idx, (label, folder)) in path.visible.into_iter().enumerate() {
                        if idx > 0 {
                            row = row.child(separator());
                        }
                        let current = idx + 1 == count;
                        let house = quiet_root && folder.as_os_str().is_empty();
                        let selector = format!("ade-files-crumb:{}", key(&folder));
                        let choose = handle.clone();
                        let segment = div()
                            .id(("path-segment", idx))
                            .debug_selector(move || selector.clone())
                            .h(px(height))
                            .when(house, |d| d.group(root_id))
                            .when(current, |d| {
                                d.min_w_0().flex_shrink_0().max_w(px(leaf_width))
                            })
                            .when(!current, |d| {
                                d.min_w(px(metrics.controls.compact))
                                    .max_w(px(metrics.widths.crumb))
                            })
                            .px(px(spacing.compact))
                            .rounded(px(radius))
                            .flex()
                            .items_center()
                            .text_size(px(size))
                            .line_height(px(line))
                            .font_weight(if current {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if current { t.text } else { t.muted })
                            .when(!house, |d| d.tooltip(tooltip(label.clone())))
                            .when(!current || matches!(surface, PathSurface::Folder), |d| {
                                d.cursor(theme::clickable_cursor())
                                    .hover(move |s| s.bg(colors.hover).text_color(t.text))
                                    .on_click(move |_, _, cx| {
                                        choose(PathAction::Folder(folder.clone()), cx)
                                    })
                            });
                        row = row.child(segment.child(if house {
                            root_crumb_mark(root_id, label, t.muted, t.text)
                        } else {
                            div().min_w_0().truncate().child(label).into_any_element()
                        }));
                    }
                    row.into_any_element()
                })
                .size_full(),
            )
    }
}

fn key(path: &std::path::Path) -> String {
    if path.as_os_str().is_empty() {
        "root".into()
    } else {
        selector_path(path)
    }
}
