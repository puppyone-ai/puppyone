//! Stateless presentation helpers for the ADE View Finder-style `Files` browser:
//! - Top Finder toolbar (`<`, `>`, folder title, `[Icons | List | Outline]` segmented
//!   switcher, search toggle)
//! - Responsive `Icons` (Grid) view
//! - `List` view (`Name` | `Date Modified` | `Size`)
//! - Bottom Path Bar (Machine › Root › Subfolders + item count)
use super::{
    FilesBrowser,
    artwork::{file_art, folder_art, list_small_art},
    state::{format_byte_size, format_modified_date, grid_columns},
};
use crate::{
    features::settings::AdeFilesView,
    localization::{Arg, t as tr, tf},
    model::Node,
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{Icon, MachineMarkSize, ProductIcon, tooltip},
        loading::LoadingMark,
    },
};
use chrono::Local;
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;

/// Machine identity rendered in the bottom path bar's first breadcrumb.
pub(super) struct MachineOrigin {
    pub label: String,
    pub mark: AnyElement,
}

impl FilesBrowser {
    pub(super) fn resolve_machine_origin(&self, cx: &App) -> MachineOrigin {
        let t = cx.palette();
        if let Some(project_id) = &self.hosted_project {
            let org_id = crate::features::cloud::owner_of(project_id, cx);
            let matched = crate::features::cloud::global_machines_read(cx).and_then(|machines| {
                org_id
                    .as_deref()
                    .and_then(|id| machines.machines().iter().find(|m| m.id == id))
                    .or_else(|| machines.machines().iter().find(|m| m.is_default))
                    .or_else(|| machines.machines().first())
            });
            if let Some(machine) = matched {
                return MachineOrigin {
                    label: crate::features::cloud::machine_name(machine),
                    mark: crate::features::cloud::machine_mark(machine)
                        .size(MachineMarkSize::Small)
                        .into_any_element(),
                };
            }
            return MachineOrigin {
                label: tr("cloud.home.location.cloud").to_owned(),
                mark: Icon::product(ProductIcon::Cloud)
                    .with_size(px(13.))
                    .stroke(1.6)
                    .color(t.muted)
                    .into_any_element(),
            };
        }
        let local_label =
            tr(crate::platform::conventions::Conventions::current().this_computer_label_key)
                .to_owned();
        MachineOrigin {
            label: local_label,
            mark: Icon::product(ProductIcon::Local)
                .with_size(px(13.))
                .stroke(1.6)
                .color(t.muted)
                .into_any_element(),
        }
    }

    /// Top 40px Finder toolbar: `<` `>` FolderTitle [spacer] `[Icons | List | Outline]` Search.
    pub(super) fn render_toolbar(
        &self,
        view_mode: AdeFilesView,
        title: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let tree_mode = view_mode == AdeFilesView::Tree;
        let can_back = self.nav.can_back() && !tree_mode;
        let can_fwd = self.nav.can_forward() && !tree_mode;
        let tint = theme::alpha(t.hover, if t.dark { 0.85 } else { 0.95 });
        let disabled_fg = theme::alpha(t.muted, 0.38);
        let nav_fg = theme::mix(t.text, t.muted, 0.45);

        let nav_btn = |id: &'static str,
                       selector: &'static str,
                       icon_name: &'static str,
                       tip_key: &'static str,
                       enabled: bool| {
            div()
                .id(id)
                .debug_selector(move || selector.into())
                .w(px(28.))
                .h(px(28.))
                .flex_none()
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(tint))
                        .tooltip(tooltip(tr(tip_key)))
                })
                .child(
                    Icon::new(icon_name)
                        .with_size(px(15.))
                        .stroke(1.65)
                        .color(if enabled { nav_fg } else { disabled_fg }),
                )
        };

        let back_btn = nav_btn(
            "ade-files-nav-back",
            "ade-files-nav-back",
            "chevron-left",
            "ade.files.back",
            can_back,
        )
        .when(can_back, |d| {
            d.on_click(cx.listener(|s, _, _, cx| s.go_back(cx)))
        });

        let fwd_btn = nav_btn(
            "ade-files-nav-forward",
            "ade-files-nav-forward",
            "chevron-right",
            "ade.files.forward",
            can_fwd,
        )
        .when(can_fwd, |d| {
            d.on_click(cx.listener(|s, _, _, cx| s.go_forward(cx)))
        });

        let seg_btn = |id: &'static str,
                       selector: &'static str,
                       icon_name: &'static str,
                       tip_key: &'static str,
                       mode: AdeFilesView| {
            let active = view_mode == mode;
            div()
                .id(id)
                .debug_selector(move || selector.into())
                .w(px(28.))
                .h(px(24.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .when(active, |d| {
                    d.bg(t.panel_raised).shadow(vec![BoxShadow {
                        inset: false,
                        color: theme::alpha(t.shadow, if t.dark { 0.32 } else { 0.09 }).into(),
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                    }])
                })
                .when(!active, |d| d.hover(move |s| s.text_color(t.text)))
                .tooltip(tooltip(tr(tip_key)))
                .on_click(cx.listener(move |s, _, _, cx| s.set_view_mode(mode, cx)))
                .child(
                    Icon::new(icon_name)
                        .with_size(px(14.))
                        .stroke(1.55)
                        .color(if active { t.text } else { t.muted }),
                )
        };

        let segmented = h_flex()
            .id("ade-files-view-switcher")
            .debug_selector(|| "ade-files-view-switcher".into())
            .flex_none()
            .p(px(2.))
            .gap(px(1.))
            .rounded(px(7.))
            .bg(tint)
            .child(seg_btn(
                "ade-files-view-grid",
                "ade-files-view-grid",
                "layout-grid",
                "ade.files.view.icons",
                AdeFilesView::Grid,
            ))
            .child(seg_btn(
                "ade-files-view-list",
                "ade-files-view-list",
                "list",
                "ade.files.view.list",
                AdeFilesView::List,
            ))
            .child(seg_btn(
                "ade-files-view-tree",
                "ade-files-view-tree",
                "list-tree",
                "ade.files.view.outline",
                AdeFilesView::Tree,
            ));

        let search_btn = div()
            .id("ade-files-search-toggle")
            .debug_selector(|| "ade-files-search-toggle".into())
            .ml(px(6.))
            .w(px(28.))
            .h(px(28.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .when(self.search_open, |d| d.bg(tint))
            .hover(move |s| s.bg(tint))
            .tooltip(tooltip(tr("ade.files.search")))
            .on_click(cx.listener(|s, _, window, cx| s.toggle_search(window, cx)))
            .child(
                Icon::new("search")
                    .with_size(px(14.))
                    .stroke(1.6)
                    .color(if self.search_open { t.text } else { nav_fg }),
            );

        h_flex()
            .id("ade-files-toolbar")
            .debug_selector(|| "ade-files-toolbar".into())
            .w_full()
            .h(px(40.))
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(2.))
            .items_center()
            .child(back_btn)
            .child(fwd_btn)
            .child(
                div()
                    .id("ade-files-title")
                    .debug_selector(|| "ade-files-title".into())
                    .ml(px(6.))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(title),
            )
            .child(segmented)
            .when(!tree_mode, |d| d.child(search_btn))
            .into_any_element()
    }

    /// Optional inline search filter bar shown directly beneath the Finder toolbar.
    pub(super) fn render_search_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.search_open {
            return None;
        }
        let input = self.search_input.as_ref()?.clone();
        let t = cx.palette();
        Some(
            h_flex()
                .id("ade-files-search-bar")
                .debug_selector(|| "ade-files-search-bar".into())
                .w_full()
                .flex_shrink_0()
                .px(px(10.))
                .pb(px(6.))
                .gap(px(6.))
                .items_center()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .h(px(28.))
                        .px(px(8.))
                        .gap(px(6.))
                        .items_center()
                        .rounded(px(7.))
                        .bg(theme::alpha(t.hover, 0.7))
                        .border_1()
                        .border_color(t.divider)
                        .child(
                            Icon::new("search")
                                .with_size(px(13.))
                                .stroke(1.6)
                                .color(t.muted),
                        )
                        .child(div().flex_1().min_w_0().child(input))
                        .child(
                            div()
                                .id("ade-files-search-close")
                                .w(px(18.))
                                .h(px(18.))
                                .rounded(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(theme::clickable_cursor())
                                .hover(move |s| s.bg(t.hover))
                                .on_click(cx.listener(|s, _, window, cx| {
                                    s.close_search(window, cx);
                                }))
                                .child(
                                    Icon::new("x")
                                        .with_size(px(12.))
                                        .stroke(1.7)
                                        .color(t.muted),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// View 1 (`Icons` / Grid): responsive `minmax(100px, 1fr)` icon grid.
    pub(super) fn render_grid(&self, items: &[Node], cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let cols = grid_columns(self.pane_width.get());
        let width_writer = self.pane_width.clone();
        let mut rows = v_flex()
            .id("ade-files-grid")
            .debug_selector(|| "ade-files-grid".into())
            .w_full()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(16.))
            .gap(px(6.));

        let mut tile_idx = 0usize;
        for chunk in items.chunks(cols) {
            let mut row = h_flex().w_full().gap(px(4.)).items_start();
            for node in chunk {
                let idx = tile_idx;
                tile_idx += 1;
                let path = node.path.clone();
                let path_selector = format!("ade-files-item:{}", path.to_string_lossy());
                let name = node.name.clone();
                let folder = node.folder;
                let art = if folder {
                    folder_art(1.0, t.dark)
                } else {
                    file_art(&name, 1.0, t.dark)
                };
                row = row.child(
                    v_flex()
                        .id(("ade-files-tile", idx))
                        .debug_selector(move || path_selector.clone())
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .pt(px(10.))
                        .pb(px(8.))
                        .px(px(4.))
                        .rounded(px(10.))
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(t.hover))
                        .tooltip(tooltip(name.clone()))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.activate_entry(path.clone(), folder, cx);
                        }))
                        .child(
                            div()
                                .h(px(54.))
                                .w_full()
                                .flex()
                                .items_end()
                                .justify_center()
                                .child(art),
                        )
                        .child(
                            div()
                                .max_w(px(94.))
                                .max_h(px(32.))
                                .overflow_hidden()
                                .text_center()
                                .text_size(px(12.))
                                .line_height(px(15.5))
                                .text_color(t.text)
                                .child(name),
                        ),
                );
            }
            // Pad incomplete final row so tiles keep the exact same width as rows above.
            for _ in chunk.len()..cols {
                row = row.child(div().flex_1().min_w_0());
            }
            rows = rows.child(row);
        }

        div()
            .id("ade-files-grid-scroll")
            .relative()
            .size_full()
            .overflow_y_scroll()
            .child(
                canvas(
                    move |bounds, _, _| width_writer.set(f32::from(bounds.size.width)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(rows)
            .into_any_element()
    }

    /// View 2 (`List`): Finder detail table (`Name` | `Date Modified` | `Size`).
    pub(super) fn render_list(&self, items: &[Node], cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let now = Local::now();
        let today = tr("ade.files.today");
        let yesterday = tr("ade.files.yesterday");
        let zebra = theme::alpha(t.hover, if t.dark { 0.42 } else { 0.58 });

        let header = h_flex()
            .w_full()
            .h(px(28.))
            .px(px(10.))
            .mb(px(2.))
            .gap(px(12.))
            .items_center()
            .border_b_1()
            .border_color(t.divider)
            .text_size(px(11.))
            .text_color(t.muted)
            .child(div().flex_1().min_w_0().child(tr("ade.files.col.name")))
            .child(
                div()
                    .w(px(116.))
                    .flex_none()
                    .child(tr("ade.files.col.modified")),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .text_right()
                    .child(tr("ade.files.col.size")),
            );

        let mut list = v_flex()
            .id("ade-files-list")
            .debug_selector(|| "ade-files-list".into())
            .w_full()
            .px(px(8.))
            .pt(px(4.))
            .pb(px(16.))
            .child(header);

        for (idx, node) in items.iter().enumerate() {
            let path = node.path.clone();
            let path_selector = format!("ade-files-item:{}", path.to_string_lossy());
            let name = node.name.clone();
            let folder = node.folder;
            let date_text = node
                .modified_ms
                .map(|ms| format_modified_date(ms, now, today, yesterday))
                .unwrap_or_else(|| "—".into());
            let size_text = if folder {
                "—".to_owned()
            } else {
                node.size.map(format_byte_size).unwrap_or_else(|| "—".into())
            };
            list = list.child(
                h_flex()
                    .id(("ade-files-row", idx))
                    .debug_selector(move || path_selector.clone())
                    .w_full()
                    .h(px(30.))
                    .px(px(10.))
                    .gap(px(12.))
                    .items_center()
                    .rounded(px(7.))
                    .when(idx % 2 == 0, |d| d.bg(zebra))
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(t.hover))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.activate_entry(path.clone(), folder, cx);
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .child(list_small_art(&name, folder, t.dark))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(t.text)
                                    .child(name),
                            )
                            .when(folder, |d| {
                                d.child(
                                    Icon::new("chevron-right")
                                        .with_size(px(13.))
                                        .stroke(1.6)
                                        .color(t.subtle),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w(px(116.))
                            .flex_none()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(date_text),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_right()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(size_text),
                    ),
            );
        }

        div()
            .id("ade-files-list-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(list)
            .into_any_element()
    }

    /// View-matched Finder skeleton shown at frame 0 while cold-switching to a
    /// different Machine whose file tree is not cached yet (prevents freezing on
    /// the previous Machine's folder).
    pub(super) fn render_switching_skeleton(
        &self,
        view_mode: AdeFilesView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let machine = self.resolve_machine_origin(cx);
        let status = tf(
            "ade.switch.connectingMachine",
            &[("machine", Arg::from(machine.label.as_str()))],
        );
        let shimmer = theme::alpha(t.hover, if t.dark { 0.65 } else { 0.88 });
        let shimmer_soft = theme::alpha(t.hover, if t.dark { 0.42 } else { 0.62 });
        let zebra = theme::alpha(t.hover, if t.dark { 0.32 } else { 0.48 });

        let skeleton_body: AnyElement = match view_mode {
            AdeFilesView::Grid => {
                let cols = grid_columns(self.pane_width.get());
                let mut rows = v_flex()
                    .w_full()
                    .px(px(14.))
                    .pt(px(10.))
                    .gap(px(8.));
                for _ in 0..2 {
                    let mut row = h_flex().w_full().gap(px(4.)).items_start();
                    for _ in 0..cols {
                        row = row.child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(8.))
                                .py(px(10.))
                                .child(
                                    div()
                                        .w(px(52.))
                                        .h(px(42.))
                                        .rounded(px(8.))
                                        .bg(shimmer),
                                )
                                .child(
                                    div()
                                        .w(px(64.))
                                        .h(px(10.))
                                        .rounded(px(5.))
                                        .bg(shimmer_soft),
                                ),
                        );
                    }
                    rows = rows.child(row);
                }
                rows.into_any_element()
            }
            AdeFilesView::List => {
                let mut list = v_flex().w_full().px(px(8.)).pt(px(4.)).gap(px(2.));
                let header = h_flex()
                    .w_full()
                    .h(px(28.))
                    .px(px(10.))
                    .mb(px(2.))
                    .gap(px(12.))
                    .items_center()
                    .border_b_1()
                    .border_color(t.divider)
                    .text_size(px(11.))
                    .text_color(t.muted)
                    .child(div().flex_1().min_w_0().child(tr("ade.files.col.name")))
                    .child(
                        div()
                            .w(px(116.))
                            .flex_none()
                            .child(tr("ade.files.col.modified")),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_right()
                            .child(tr("ade.files.col.size")),
                    );
                list = list.child(header);
                for idx in 0..5 {
                    let name_w = if idx % 2 == 0 { 132. } else { 96. };
                    list = list.child(
                        h_flex()
                            .w_full()
                            .h(px(30.))
                            .px(px(10.))
                            .gap(px(12.))
                            .items_center()
                            .rounded(px(7.))
                            .when(idx % 2 == 0, |d| d.bg(zebra))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().size(px(16.)).rounded(px(4.)).bg(shimmer))
                                    .child(
                                        div()
                                            .w(px(name_w))
                                            .h(px(11.))
                                            .rounded(px(5.))
                                            .bg(shimmer),
                                    ),
                            )
                            .child(div().w(px(74.)).h(px(10.)).rounded(px(5.)).bg(shimmer_soft))
                            .child(div().w(px(40.)).h(px(10.)).rounded(px(5.)).bg(shimmer_soft)),
                    );
                }
                list.into_any_element()
            }
            AdeFilesView::Tree => div().into_any_element(),
        };

        v_flex()
            .id("ade-files-switching")
            .debug_selector(|| "ade-files-switching".into())
            .size_full()
            .child(skeleton_body)
            .child(
                h_flex()
                    .w_full()
                    .pt(px(14.))
                    .px(px(16.))
                    .gap(px(8.))
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(LoadingMark::new("ade-files-switching-loading").beside(status.clone()))
                    .child(status),
            )
            .into_any_element()
    }

    pub(super) fn render_switching_error(
        &self,
        err: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        v_flex()
            .id("ade-files-switching-error")
            .debug_selector(|| "ade-files-switching-error".into())
            .size_full()
            .items_center()
            .justify_center()
            .p(px(24.))
            .gap(px(8.))
            .child(
                div()
                    .max_w(px(280.))
                    .text_center()
                    .text_size(px(12.5))
                    .text_color(t.danger)
                    .child(err),
            )
            .into_any_element()
    }

    /// Quiet loading / empty / error body when a folder is reading or has no items.
    pub(super) fn render_state_body(
        &self,
        loading: bool,
        error: Option<String>,
        filtered: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        if loading {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(LoadingMark::new("ade-files-loading").beside(tr("ade.files.loading")))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(tr("ade.files.loading")),
                )
                .into_any_element();
        }
        if let Some(err) = error {
            let retry_path = self.nav.current.clone();
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(24.))
                .gap(px(8.))
                .child(
                    div()
                        .max_w(px(280.))
                        .text_center()
                        .text_size(px(12.5))
                        .text_color(t.danger)
                        .child(err),
                )
                .child(
                    div()
                        .id("ade-files-retry")
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(t.hover)
                        .text_size(px(12.))
                        .text_color(t.text)
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.retry_current_folder(&retry_path, cx);
                        }))
                        .child(tr("common.action.retry")),
                )
                .into_any_element();
        }
        let message = if filtered {
            tr("ade.files.noMatches")
        } else {
            tr("ade.files.emptyFolder")
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.subtle)
                    .child(message),
            )
            .into_any_element()
    }

    /// Bottom 30px Finder path bar: `[Machine] › [Root] › [Subdir...]  {N} items`.
    pub(super) fn render_pathbar(
        &self,
        view_mode: AdeFilesView,
        root_name: String,
        item_count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let tree_mode = view_mode == AdeFilesView::Tree;
        let machine = self.resolve_machine_origin(cx);
        let crumbs = if tree_mode || self.session.read(cx).switching_target().is_some() {
            Vec::new()
        } else {
            self.nav.breadcrumbs()
        };
        let at_root = crumbs.is_empty();
        let tint = theme::alpha(t.hover, 0.9);
        let sep_color = theme::mix(t.subtle, t.border, 0.45);

        let mut bar = h_flex()
            .id("ade-files-pathbar")
            .debug_selector(|| "ade-files-pathbar".into())
            .w_full()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(2.))
            .items_center()
            .border_t_1()
            .border_color(t.divider)
            .text_size(px(12.))
            .text_color(t.muted);

        let mut trail = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap(px(2.));

        // Machine crumb (jumps to workspace root)
        trail = trail
            .child(
                h_flex()
                    .id("ade-files-crumb-machine")
                    .debug_selector(|| "ade-files-crumb:machine".into())
                    .flex_shrink_0()
                    .px(px(5.))
                    .py(px(2.))
                    .gap(px(5.))
                    .items_center()
                    .rounded(px(5.))
                    .text_color(if at_root { t.text } else { t.muted })
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(tint).text_color(t.text))
                    .on_click(cx.listener(|s, _, _, cx| s.navigate_to(PathBuf::new(), cx)))
                    .child(machine.mark)
                    .child(machine.label),
            )
            .child(div().flex_shrink_0().text_color(sep_color).child("›"))
            .child(
                div()
                    .id("ade-files-crumb-root")
                    .debug_selector(|| "ade-files-crumb:root".into())
                    .flex_shrink_0()
                    .max_w(px(140.))
                    .truncate()
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .text_color(if at_root { t.text } else { t.muted })
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(tint).text_color(t.text))
                    .on_click(cx.listener(|s, _, _, cx| s.navigate_to(PathBuf::new(), cx)))
                    .child(root_name),
            );

        let last_idx = crumbs.len().saturating_sub(1);
        for (idx, (label, path)) in crumbs.into_iter().enumerate() {
            let is_here = idx == last_idx;
            let selector = format!("ade-files-crumb:{}", path.to_string_lossy());
            trail = trail
                .child(div().flex_shrink_0().text_color(sep_color).child("›"))
                .child(
                    div()
                        .id(("ade-files-crumb", idx))
                        .debug_selector(move || selector.clone())
                        .min_w_0()
                        .max_w(px(140.))
                        .truncate()
                        .px(px(5.))
                        .py(px(2.))
                        .rounded(px(5.))
                        .text_color(if is_here { t.text } else { t.muted })
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(tint).text_color(t.text))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.navigate_to(path.clone(), cx);
                        }))
                        .child(label),
                );
        }

        bar = bar.child(trail);
        if !tree_mode && let Some(count) = item_count {
            let count_label = tf("ade.files.itemCount", &[("count", Arg::from(count))]);
            bar = bar.child(
                div()
                    .id("ade-files-count")
                    .debug_selector(|| "ade-files-count".into())
                    .flex_shrink_0()
                    .pl(px(8.))
                    .text_size(px(12.))
                    .text_color(t.subtle)
                    .child(count_label),
            );
        }
        bar.into_any_element()
    }
}
