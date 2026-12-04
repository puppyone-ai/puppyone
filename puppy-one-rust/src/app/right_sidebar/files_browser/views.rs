//! Stateless presentation helpers for the ADE View `Files` browser following
//! `ade-drawer-cleanup/v3.1.html` (streamlined so low-frequency view switching
//! lives inside `···` and `Settings`):
//! - Row 2 (38px nav bar): `<` Back / `>` Forward, interactive folder path
//!   breadcrumbs (collapsing deep trails into a clickable `…` ancestor menu),
//!   and inline Search (`🔍` expands the search pill right in Row 2 with `Esc`).
//! - `Icons` (Grid) view using canonical `48×48` v1.2.1 tactile skeuomorphic
//!   [`FileTileIcon`] tiles with single-line truncated filenames (`minmax(82px, 1fr)`).
//! - Clean headerless `List` view (`Name` | `Date` | `Size`) using `18×18`
//!   v1.2.1 [`FileTileIcon`] icons on pure canvas ground with hover tint.
//! - Recursive search result list showing each match's parent folder path on
//!   the right.
use super::{
    FilesBrowser,
    state::{collapse_breadcrumbs, format_modified_date, grid_columns},
};
use crate::{
    features::{cloud::CatalogState, settings::AdeFilesView},
    localization::{Arg, t as tr, tf},
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance as _,
        components::{
            ComputerIdentity, FileTileIcon, Icon, MenuItem, MenuVariant, PopoverMenu, TilePose,
            spin_period_secs, tooltip,
        },
        loading::{LoaderSize, LoadingMark, Tone},
        resource_drag::ResourceDrag,
    },
};
use chrono::Local;
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::{path::PathBuf, time::Instant};

/// Uniform row height for virtualized Grid rows (`8px` top + `48px` v1.2.1 icon
/// box + `5px` gap + `16px` single-line label + `6px` bottom + `2px` inter-row gap).
const GRID_ROW_HEIGHT: f32 = 85.;

/// Uniform row height for virtualized List and Search result rows.
const LIST_ROW_HEIGHT: f32 = 30.;

impl FilesBrowser {
    /// Builds a standard workspace [`ResourceDrag`] payload for one file or
    /// folder entry so it can be dropped onto Local/Cloud Chats, Terminals, or
    /// Editor panes using the same contract as the left `Explorer`.
    fn resource_drag(&self, path: PathBuf, name: &str, folder: bool, cx: &App) -> ResourceDrag {
        ResourceDrag {
            single_file: !folder,
            paths: vec![path],
            label: name.to_owned().into(),
            workspace: self.session.read(cx).workspace().cloned(),
            native: Default::default(),
        }
    }

    fn resolve_machine_label(&self, cx: &App) -> String {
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
        let identities = if let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade)
        {
            sessions
                .read(cx)
                .library()
                .resolve_computer_identities(&cloud_ids)
        } else {
            crate::app::sessions::Library::default().resolve_computer_identities(&cloud_ids)
        };
        if let Some(project_id) = &self.hosted_project {
            let fallback = ComputerIdentity::local_default();
            let identity = identities.get(project_id).unwrap_or(&fallback);
            let default_name = cloud_entries
                .iter()
                .find(|(id, _)| id == project_id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
            return identity
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(default_name);
        }
        identities
            .get("local")
            .and_then(|id| id.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                tr(crate::platform::conventions::Conventions::current().this_computer_label_key)
                    .to_owned()
            })
    }

    /// Row 2 (`v3.1.html` `.nav`, 38px):
    /// - Browsing: `<` `>` `[… ›] [parent ›] [current]` ... `🔍`
    /// - Searching: `<` `>` `[🔍  query                    Esc]`
    pub(super) fn render_toolbar(
        &self,
        view_mode: AdeFilesView,
        root_name: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let tree_mode = view_mode == AdeFilesView::Tree;
        let hover_bg = if t.agent_stage {
            theme::alpha(t.hover, 0.65)
        } else {
            t.hover
        };
        let sep_color = theme::mix(t.subtle, t.border, 0.45);
        let disabled_fg = theme::mix(t.subtle, t.border, 0.5);

        let can_back = !tree_mode && self.nav.can_back();
        let can_fwd = !tree_mode && self.nav.can_forward();

        let back_btn = div()
            .id("ade-files-nav-back")
            .debug_selector(|| "ade-files-nav-back".into())
            .w(px(26.))
            .h(px(26.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .when(can_back, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .tooltip(tooltip(tr("ade.files.back")))
                    .on_click(cx.listener(|s, _, _, cx| s.go_back(cx)))
            })
            .child(
                Icon::new("chevron-left")
                    .with_size(px(15.))
                    .stroke(1.5)
                    .color(if can_back { t.muted } else { disabled_fg }),
            );

        let fwd_btn = div()
            .id("ade-files-nav-forward")
            .debug_selector(|| "ade-files-nav-forward".into())
            .w(px(26.))
            .h(px(26.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .when(can_fwd, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .tooltip(tooltip(tr("ade.files.forward")))
                    .on_click(cx.listener(|s, _, _, cx| s.go_forward(cx)))
            })
            .child(
                Icon::new("chevron-right")
                    .with_size(px(15.))
                    .stroke(1.5)
                    .color(if can_fwd { t.muted } else { disabled_fg }),
            );

        let mut bar = h_flex()
            .id("ade-files-toolbar")
            .debug_selector(|| "ade-files-toolbar".into())
            .w_full()
            .h(px(38.))
            .flex_shrink_0()
            .px(px(6.))
            .gap(px(2.))
            .items_center()
            .child(back_btn)
            .child(fwd_btn);

        if self.search_open
            && let Some(input) = self.search_input.clone()
        {
            let find_bg = if t.dark {
                theme::alpha(t.hover, 0.72)
            } else {
                theme::mix(t.hover, t.sidebar, 0.5)
            };
            let find_box = h_flex()
                .id("ade-files-search-bar")
                .debug_selector(|| "ade-files-search-bar".into())
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .ml(px(4.))
                .mr(px(2.))
                .px(px(8.))
                .gap(px(6.))
                .items_center()
                .rounded(px(7.))
                .bg(find_bg)
                .child(
                    Icon::new("search")
                        .with_size(px(14.))
                        .stroke(1.5)
                        .color(t.muted),
                )
                .child(div().flex_1().min_w_0().child(input))
                .child(
                    div()
                        .id("ade-files-search-close")
                        .debug_selector(|| "ade-files-search-close".into())
                        .flex_none()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .text_size(px(11.5))
                        .text_color(t.muted)
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(hover_bg).text_color(t.text))
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.close_search(window, cx);
                        }))
                        .child("Esc"),
                );
            return bar.child(find_box).into_any_element();
        }

        let crumbs = if tree_mode || self.session.read(cx).switching_target().is_some() {
            Vec::new()
        } else {
            self.nav.breadcrumbs()
        };
        let collapsed = collapse_breadcrumbs(&root_name, &crumbs, 3);

        let mut trail = h_flex()
            .id("ade-files-crumbs")
            .debug_selector(|| "ade-files-crumbs".into())
            .flex_1()
            .min_w_0()
            .ml(px(4.))
            .overflow_hidden()
            .items_center()
            .gap(px(3.));

        if !collapsed.hidden.is_empty() {
            let hidden_ancestors = collapsed.hidden;
            let host = cx.weak_entity();
            let ellipsis_trigger = gpui_kit::base::Button::new("ade-files-crumb-ellipsis")
                .debug_selector(|| "ade-files-crumb-ellipsis".into())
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
                .when(self.crumbs_menu_open, |d| d.bg(hover_bg).text_color(t.text))
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child("…");
            let ellipsis_menu = PopoverMenu::new("ade-files-crumb-ellipsis-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(metric::MENU_PADDING))
                .open(self.crumbs_menu_open)
                .on_open_change({
                    let host = host.clone();
                    move |opened, _, cx| {
                        let _ = host.update(cx, |s, cx| {
                            if s.crumbs_menu_open != *opened {
                                s.crumbs_menu_open = *opened;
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
                            "ade-files-crumb-menu:root".to_owned()
                        } else {
                            format!("ade-files-crumb-menu:{}", path.to_string_lossy())
                        };
                        menu = menu.item(
                            MenuItem::new(label.clone())
                                .selector(selector)
                                .icon("folder")
                                .on_click(move |_, cx| {
                                    let _ = host.update(cx, |s, cx| {
                                        s.crumbs_menu_open = false;
                                        s.navigate_to(path.clone(), cx);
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
            let is_here = idx == last_idx;
            let is_root = path.as_os_str().is_empty();
            let selector = if is_root {
                "ade-files-crumb:root".to_owned()
            } else {
                format!("ade-files-crumb:{}", path.to_string_lossy())
            };
            let id = if is_root {
                ElementId::Name("ade-files-crumb-root".into())
            } else {
                ElementId::NamedInteger("ade-files-crumb".into(), idx as u64)
            };
            trail = trail.child(
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .min_w(px(22.))
                    .when(is_here, |d| d.flex_shrink_0().max_w(px(160.)))
                    .when(!is_here, |d| d.flex_shrink(1.).max_w(px(140.)))
                    .truncate()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(5.))
                    .text_size(px(13.))
                    .font_weight(if is_here {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_here { t.text } else { t.muted })
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg).text_color(t.text))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.navigate_to(path.clone(), cx);
                    }))
                    .child(label),
            );
        }

        let search_btn = div()
            .id("ade-files-search-toggle")
            .debug_selector(|| "ade-files-search-toggle".into())
            .w(px(26.))
            .h(px(26.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover_bg))
            .tooltip(tooltip(tr("ade.files.search")))
            .on_click(cx.listener(|s, _, window, cx| s.toggle_search(window, cx)))
            .child(
                Icon::new("search")
                    .with_size(px(15.))
                    .stroke(1.5)
                    .color(t.muted),
            );

        bar = bar.child(trail).child(search_btn);
        bar.into_any_element()
    }

    /// View 1 (`Icons` / Grid, `v1.2.3.html` right-sidebar drawer): virtualized
    /// responsive `minmax(82px, 1fr)` icon grid using canonical `48×48` v1.2.3
    /// tactile skeuomorphic [`FileTileIcon`]s (with empty/populated folders and
    /// hover/press/open crack motion without a hover background plate) and single-line truncated
    /// filenames. Renders only the rows intersecting the viewport via
    /// [`uniform_list`] so multi-thousand-entry local folders scroll at constant
    /// O(viewport) frame cost.
    pub(super) fn render_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let cols = grid_columns(self.pane_width.get());
        let row_count = self.dir_cache.entries.len().div_ceil(cols);
        let scroll = self.grid_scroll.clone();
        let width_writer = self.pane_width.clone();
        let host = cx.weak_entity();

        let list = uniform_list(
            "ade-files-grid-scroll",
            row_count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                #[cfg(test)]
                {
                    s.painted_grid_rows += range.len();
                }
                let t = cx.palette();
                let reduce_motion = cx.reduce_motion();
                let now = Instant::now();
                let icon_theme = s.preferences.read(cx).state.file_icon_theme.clone();
                let entries = &s.dir_cache.entries;
                let mut rows = Vec::with_capacity(range.len());

                for row_idx in range {
                    let start = row_idx * cols;
                    if start >= entries.len() {
                        break;
                    }
                    let end = (start + cols).min(entries.len());
                    let mut row = h_flex()
                        .w_full()
                        .h(px(GRID_ROW_HEIGHT))
                        .pb(px(2.))
                        .gap(px(4.))
                        .items_start();

                    for (offset, entry) in entries[start..end].iter().enumerate() {
                        let idx = start + offset;
                        let path = entry.path.clone();
                        let path_selector = entry.selector.clone();
                        let name = entry.name.clone();
                        let folder = entry.folder;
                        let folder_empty = entry.folder_empty;
                        let spin_period = if folder {
                            None
                        } else {
                            spin_period_secs(&po_contracts::formats::semantic_kind(&name, None, None))
                        };
                        let pose = if reduce_motion {
                            TilePose::REST
                        } else {
                            s.tile_motions.pose(&path, now)
                        };
                        let label_opacity = if reduce_motion {
                            if s.hovered_tile.as_ref() == Some(&path) {
                                1.0
                            } else {
                                0.78
                            }
                        } else {
                            pose.label_opacity()
                        };
                        let art = if folder {
                            FileTileIcon::folder(icon_theme.clone())
                                .folder_empty(folder_empty)
                                .size_px(48.)
                                .pose(pose)
                                .into_any_element()
                        } else {
                            FileTileIcon::file(name.clone(), icon_theme.clone())
                                .size_px(48.)
                                .pose(pose)
                                .into_any_element()
                        };
                        let drag = s.resource_drag(path.clone(), &name, folder, cx);
                        let hover_path = path.clone();
                        let down_path = path.clone();
                        let up_path = path.clone();
                        row = row.child(
                            v_flex()
                                .id(("ade-files-tile", idx))
                                .debug_selector(move || path_selector.clone())
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(5.))
                                .pt(px(8.))
                                .pb(px(6.))
                                .px(px(2.))
                                .rounded(px(8.))
                                .cursor(theme::clickable_cursor())
                                .tooltip(tooltip(name.clone()))
                                .on_hover(cx.listener(move |s, hovered: &bool, _, cx| {
                                    s.on_tile_hover(&hover_path, *hovered, spin_period, cx);
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, cx| {
                                        s.on_tile_press(&down_path, true, cx);
                                    }),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, cx| {
                                        s.on_tile_press(&up_path, false, cx);
                                    }),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.trigger_tile_open(path.clone(), folder, spin_period, cx);
                                }))
                                .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                                .child(
                                    div()
                                        .h(px(48.))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(art),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(2.))
                                        .truncate()
                                        .text_center()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(t.text)
                                        .opacity(label_opacity)
                                        .child(name),
                                ),
                        );
                    }
                    for _ in (end - start)..cols {
                        row = row.child(div().flex_1().min_w_0());
                    }
                    rows.push(row.into_any_element());
                }
                rows
            }),
        )
        .size_full()
        .px(px(10.))
        .pt(px(6.))
        .pb(px(12.))
        .track_scroll(&scroll);

        div()
            .id("ade-files-grid")
            .debug_selector(|| "ade-files-grid".into())
            .relative()
            .size_full()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let width = f32::from(bounds.size.width);
                        if width > 0. {
                            let prev_cols = grid_columns(width_writer.get());
                            width_writer.set(width);
                            if grid_columns(width) != prev_cols {
                                let host = host.clone();
                                window.defer(cx, move |_, cx| {
                                    let _ = host.update(cx, |_, cx| cx.notify());
                                });
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(list)
            .child(crate::ui::scrollbar::vertical(
                "ade-files-grid-scrollbar",
                &scroll,
            ))
            .into_any_element()
    }

    /// View 2 (`List`): virtualized headerless `v3.1.html` list (`Name` | `Date`
    /// | `Size`) on pure canvas ground with hover tint and no folder dashes.
    /// Renders only visible rows via [`uniform_list`].
    pub(super) fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.dir_cache.entries.len();
        let scroll = self.list_scroll.clone();

        let list = uniform_list(
            "ade-files-list-scroll",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                #[cfg(test)]
                {
                    s.painted_list_rows += range.len();
                }
                let t = cx.palette();
                let icon_theme = s.preferences.read(cx).state.file_icon_theme.clone();
                let now = Local::now();
                let today = tr("ade.files.today");
                let yesterday = tr("ade.files.yesterday");
                let entries = &s.dir_cache.entries;
                let mut rows = Vec::with_capacity(range.len());

                for idx in range {
                    let Some(entry) = entries.get(idx) else {
                        break;
                    };
                    let path = entry.path.clone();
                    let path_selector = entry.selector.clone();
                    let name = entry.name.clone();
                    let folder = entry.folder;
                    let folder_empty = entry.folder_empty;
                    let date_text = if folder {
                        String::new()
                    } else {
                        entry
                            .modified_ms
                            .map(|ms| format_modified_date(ms, now, today, yesterday))
                            .unwrap_or_default()
                    };
                    let size_text = entry.size_text.clone();
                    let drag = s.resource_drag(path.clone(), &name, folder, cx);
                    rows.push(
                        h_flex()
                            .id(("ade-files-row", idx))
                            .debug_selector(move || path_selector.clone())
                            .w_full()
                            .h(px(LIST_ROW_HEIGHT))
                            .px(px(10.))
                            .gap(px(10.))
                            .items_center()
                            .rounded(px(7.))
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.activate_entry(path.clone(), folder, cx);
                            }))
                            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .w(px(18.))
                                            .h(px(18.))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(t.muted)
                                            .child(if folder {
                                                FileTileIcon::folder(icon_theme.clone())
                                                    .folder_empty(folder_empty)
                                                    .size_px(18.)
                                                    .into_any_element()
                                            } else {
                                                FileTileIcon::file(name.clone(), icon_theme.clone())
                                                    .size_px(18.)
                                                    .into_any_element()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.))
                                            .text_color(t.text)
                                            .child(name),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(t.muted)
                                    .child(date_text),
                            )
                            .child(
                                div()
                                    .w(px(60.))
                                    .flex_none()
                                    .text_right()
                                    .text_size(px(12.))
                                    .text_color(t.muted)
                                    .child(size_text),
                            )
                            .into_any_element(),
                    );
                }
                rows
            }),
        )
        .size_full()
        .px(px(8.))
        .pt(px(4.))
        .pb(px(16.))
        .track_scroll(&scroll);

        div()
            .id("ade-files-list")
            .debug_selector(|| "ade-files-list".into())
            .relative()
            .size_full()
            .child(list)
            .child(crate::ui::scrollbar::vertical(
                "ade-files-list-scrollbar",
                &scroll,
            ))
            .into_any_element()
    }

    /// Recursive search matches (`v3.1.html` "搜索中"): virtualized list with
    /// file/folder icon + name on the left, muted parent breadcrumb (`where`)
    /// right-aligned on the right.
    pub(super) fn render_search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.search_cache.hits.len();
        let scroll = self.search_scroll.clone();

        let list = uniform_list(
            "ade-files-search-scroll",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                #[cfg(test)]
                {
                    s.painted_search_rows += range.len();
                }
                let t = cx.palette();
                let icon_theme = s.preferences.read(cx).state.file_icon_theme.clone();
                let hits = &s.search_cache.hits;
                let mut rows = Vec::with_capacity(range.len());

                for idx in range {
                    let Some(hit) = hits.get(idx) else {
                        break;
                    };
                    let path = hit.path.clone();
                    let path_selector = hit.selector.clone();
                    let name = hit.name.clone();
                    let folder = hit.folder;
                    let folder_empty = hit.folder_empty;
                    let location = hit.location.clone();
                    let drag = s.resource_drag(path.clone(), &name, folder, cx);
                    rows.push(
                        h_flex()
                            .id(("ade-files-search-row", idx))
                            .debug_selector(move || path_selector.clone())
                            .w_full()
                            .h(px(LIST_ROW_HEIGHT))
                            .px(px(10.))
                            .gap(px(10.))
                            .items_center()
                            .rounded(px(7.))
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.activate_entry(path.clone(), folder, cx);
                            }))
                            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .w(px(18.))
                                            .h(px(18.))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(t.muted)
                                            .child(if folder {
                                                FileTileIcon::folder(icon_theme.clone())
                                                    .folder_empty(folder_empty)
                                                    .size_px(18.)
                                                    .into_any_element()
                                            } else {
                                                FileTileIcon::file(name.clone(), icon_theme.clone())
                                                    .size_px(18.)
                                                    .into_any_element()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.))
                                            .text_color(t.text)
                                            .child(name),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(170.))
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(t.muted)
                                    .child(location),
                            )
                            .into_any_element(),
                    );
                }
                rows
            }),
        )
        .size_full()
        .px(px(8.))
        .pt(px(4.))
        .pb(px(16.))
        .track_scroll(&scroll);

        div()
            .id("ade-files-search-results")
            .debug_selector(|| "ade-files-search-results".into())
            .relative()
            .size_full()
            .child(list)
            .child(crate::ui::scrollbar::vertical(
                "ade-files-search-scrollbar",
                &scroll,
            ))
            .into_any_element()
    }

    /// Centered loading mark shown at frame 0 while cold-switching to a
    /// different Machine whose file tree is not cached yet.
    pub(super) fn render_switching_skeleton(
        &self,
        _view_mode: AdeFilesView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let machine_label = self.resolve_machine_label(cx);
        let status = tf(
            "ade.switch.connectingMachine",
            &[("machine", Arg::from(machine_label.as_str()))],
        );

        div()
            .id("ade-files-switching")
            .debug_selector(|| "ade-files-switching".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                LoadingMark::new("ade-files-switching-loading")
                    .area()
                    .size(LoaderSize::Md)
                    .tone(Tone::Neutral)
                    .label(status),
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
}
