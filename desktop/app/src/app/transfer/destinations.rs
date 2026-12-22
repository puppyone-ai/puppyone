//! A folder-only Files viewport. The drawer owns the skin and icon theme.
//! The modal has independent focus, scroll, view mode and browsing history.
use super::{
    picker::{Folder, Navigate},
    *,
};
use crate::{
    app::right_sidebar::{file_control, grid_row},
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{ComputerMark, Icon, TilePose, tooltip},
        scrollbar,
    },
};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

impl Transfers {
    pub(super) fn destination_browser(
        &self,
        picker: &Picker,
        width: f32,
        viewport: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let files = visuals::files();
        let spacing = visuals::spacing();
        let drawer = visuals::drawer();
        let geometry = self.browser.read(cx).grid_geometry();
        let loading = picker.pending.is_some();
        let count = picker
            .current
            .as_ref()
            .map_or(picker.places.len(), |c| c.children.len());
        let grid = picker.current.is_some() && picker.grid;
        let cols = if grid {
            geometry.grid_columns(width)
        } else {
            1
        };
        let height = (3. * geometry.pitch + files.grid_top + files.grid_bottom)
            .min((f32::from(viewport) - 4. * drawer.files.toolbar).max(geometry.pitch));
        let height = if picker.current.is_none() {
            height.min(files.list_height * picker.places.len().max(2) as f32 + 2. * spacing.normal)
        } else {
            height
        };
        let body = if loading || count == 0 {
            let message = if loading {
                "ade.files.loading"
            } else if picker.current.is_none() {
                "ade.transfer.unavailable"
            } else {
                "ade.transfer.noFolders"
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.muted)
                .text_size(px(theme::ty().left.content))
                .child(tr(message))
                .into_any_element()
        } else {
            let scroll = picker.scroll.clone();
            let rows = uniform_list(
                if grid {
                    "transfer-grid-scroll"
                } else {
                    "transfer-list-scroll"
                },
                count.div_ceil(cols),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let Some(Panel {
                        stage: Stage::Choose(picker),
                        ws,
                        ..
                    }) = &s.transfer
                    else {
                        return Vec::new();
                    };
                    let browser = s.browser.read(cx);
                    let icon_theme = browser.icon_theme(cx);
                    let mut rows = Vec::with_capacity(range.len());
                    for row_index in range {
                        let Some(folder) = &picker.current else {
                            let Some(place) = picker.places.get(row_index) else {
                                break;
                            };
                            let blocked = picker.blocked(place.target.as_ref(), ws);
                            let open = Navigate::Open(place.clone());
                            let mark =
                                ComputerMark::from_identity(&place.identity).size(files.icon);
                            rows.push(
                                h_flex()
                                    .id(("transfer-computer", row_index))
                                    .debug_selector(move || {
                                        format!("transfer-location-{row_index}")
                                    })
                                    .w_full()
                                    .h(px(files.list_height))
                                    .items_center()
                                    .rounded(px(visuals::corners().field))
                                    .px(px(spacing.normal))
                                    .aria_label(place.title.clone())
                                    .tooltip(tooltip(place.title.clone()))
                                    .child(browser.list_name(
                                        place.title.clone(),
                                        mark.into_any_element(),
                                        cx,
                                    ))
                                    .when(blocked, |row| row.opacity(0.5))
                                    .when(!blocked, |row| {
                                        row.cursor(theme::clickable_cursor())
                                            .hover(move |d| d.bg(t.hover))
                                            .child(
                                                Icon::new("chevron-right")
                                                    .with_size(px(drawer.controls.small_icon))
                                                    .color(t.subtle),
                                            )
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.navigate_transfer(open.clone(), cx)
                                            }))
                                    })
                                    .into_any_element(),
                            );
                            continue;
                        };
                        let mut row = if grid {
                            grid_row(geometry.pitch)
                        } else {
                            h_flex().w_full()
                        };
                        for idx in
                            row_index * cols..((row_index + 1) * cols).min(folder.children.len())
                        {
                            let entry = &folder.children[idx];
                            let child = Navigate::Child(entry.path.clone());
                            let item = if grid {
                                browser
                                    .grid_tile(
                                        ("transfer-tile", idx),
                                        entry,
                                        false,
                                        TilePose::REST,
                                        TilePose::REST.label_opacity(),
                                        &icon_theme,
                                        cx,
                                    )
                                    .hover(move |d| d.bg(t.hover))
                            } else {
                                browser.list_row(
                                    ("transfer-row", idx),
                                    entry,
                                    false,
                                    None,
                                    &icon_theme,
                                    cx,
                                )
                            };
                            row = row.child(
                                item.debug_selector(move || format!("transfer-location-{idx}"))
                                    .aria_label(entry.name.clone())
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.navigate_transfer(child.clone(), cx)
                                    })),
                            );
                        }
                        rows.push(row.into_any_element());
                    }
                    rows
                }),
            )
            .size_full()
            .px(px(if grid {
                files.grid_inset
            } else {
                spacing.normal
            }))
            .pt(px(if grid { files.grid_top } else { spacing.tight }))
            .pb(px(if grid {
                files.grid_bottom
            } else {
                spacing.tight
            }))
            .track_scroll(&scroll);
            div()
                .relative()
                .size_full()
                .child(rows)
                .child(scrollbar::vertical("transfer-scrollbar", &scroll))
                .into_any_element()
        };
        v_flex()
            .w_full()
            .flex_none()
            .border_y_1()
            .border_color(t.drawer_colors().separator)
            .child(self.destination_toolbar(picker, width, cx))
            .child(
                div()
                    .w_full()
                    .h(px(height))
                    .overflow_hidden()
                    .debug_selector(move || {
                        if grid {
                            "transfer-grid".into()
                        } else {
                            "transfer-list".into()
                        }
                    })
                    .child(body),
            )
            .into_any_element()
    }

    fn destination_toolbar(
        &self,
        picker: &Picker,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let drawer = visuals::drawer();
        let ready = picker.pending.is_none();
        let mut bar = h_flex()
            .w_full()
            .items_center()
            .gap(px(spacing.micro))
            .h(px(drawer.files.toolbar))
            .text_size(px(theme::ty().left.content))
            .text_color(t.text);
        let Some(folder) = picker.current.as_ref() else {
            return bar
                .px(px(spacing.panel))
                .child(tr("settings.nav.computers"))
                .into_any_element();
        };
        let can_forward = ready && folder.nav.can_forward();
        bar = bar
            .child(
                file_control(
                    "transfer-back",
                    "chevron-left",
                    tr("ade.files.back"),
                    ready,
                    false,
                    cx,
                )
                .when(ready, |b| {
                    b.on_click(cx.listener(|s, _, _, cx| s.navigate_transfer(Navigate::Back, cx)))
                }),
            )
            .child(
                file_control(
                    "transfer-forward",
                    "chevron-right",
                    tr("ade.files.forward"),
                    can_forward,
                    false,
                    cx,
                )
                .when(can_forward, |b| {
                    b.on_click(
                        cx.listener(|s, _, _, cx| s.navigate_transfer(Navigate::Forward, cx)),
                    )
                }),
            )
            .child(self.destination_path(folder, width, cx));
        for (grid, id, icon, label) in [
            (
                true,
                "transfer-view-grid",
                "layout-grid",
                "ade.files.view.icons",
            ),
            (false, "transfer-view-list", "list", "ade.files.view.list"),
        ] {
            bar = bar.child(
                file_control(id, icon, tr(label), ready, picker.grid == grid, cx).when(
                    ready,
                    |button| {
                        button.on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(Panel {
                                stage: Stage::Choose(p),
                                ..
                            }) = &mut s.transfer
                                && p.grid != grid
                            {
                                p.grid = grid;
                                p.scroll = UniformListScrollHandle::new();
                                cx.notify();
                            }
                        }))
                    },
                ),
            );
        }
        bar.into_any_element()
    }

    fn destination_path(&self, folder: &Folder, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let drawer = visuals::drawer();
        let crumbs = folder.nav.breadcrumbs();
        let mut path = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .overflow_hidden()
            .gap(px(spacing.micro))
            .child(
                div()
                    .id("transfer-computers")
                    .flex_none()
                    .p(px(spacing.tight))
                    .tooltip(tooltip(tr("settings.nav.computers")))
                    .rounded(px(visuals::corners().field))
                    .cursor(theme::clickable_cursor())
                    .hover(move |d| d.bg(t.hover))
                    .child(
                        ComputerMark::from_identity(&folder.place.identity)
                            .size(visuals::files().icon),
                    )
                    .on_click(
                        cx.listener(|s, _, _, cx| s.navigate_transfer(Navigate::Computers, cx)),
                    ),
            );
        // Retain the root for a one-click jump out of a deep folder.
        let mut segments = vec![(folder.place.title.clone(), PathBuf::new())];
        let visible = if width < drawer.widths.crumb * 3. {
            1
        } else {
            2
        };
        if crumbs.len() > visible {
            segments.push(("…".to_owned(), crumbs[crumbs.len() - visible - 1].1.clone()));
        }
        segments.extend(
            crumbs.into_iter().skip(
                folder
                    .nav
                    .current
                    .components()
                    .count()
                    .saturating_sub(visible),
            ),
        );
        let len = segments.len();
        for (i, (name, target)) in segments.into_iter().enumerate() {
            if i > 0 {
                path = path.child(
                    Icon::new("chevron-right")
                        .with_size(px(drawer.controls.small_icon))
                        .color(t.subtle),
                );
            }
            let current = i + 1 == len;
            let hint = if target.as_os_str().is_empty() {
                folder.place.title.clone()
            } else {
                target.display().to_string()
            };
            path = path.child(
                div()
                    .id(("transfer-crumb", i))
                    .min_w_0()
                    .truncate()
                    .rounded(px(visuals::corners().field))
                    .px(px(spacing.tight))
                    .tooltip(tooltip(hint))
                    .when(!current, |d| {
                        d.text_color(t.muted)
                            .cursor(theme::clickable_cursor())
                            .hover(move |r| r.bg(t.hover).text_color(t.text))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.navigate_transfer(Navigate::Child(target.clone()), cx)
                            }))
                    })
                    .child(name),
            );
        }
        path.into_any_element()
    }
}
