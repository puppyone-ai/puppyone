//! Stateless presentation helpers for the ADE View `Files` browser following
//! `ade-drawer-cleanup/v3.1.html` (streamlined so low-frequency view switching
//! lives inside `···` and `Settings`):
//! - Row 2 (38px nav bar): `<` Back / `>` Forward, interactive folder path
//!   breadcrumbs (collapsing deep trails into a clickable `…` ancestor menu),
//!   and inline search (the drawer header opens the field in Row 2).
//! - `Icons` (Grid) view using canonical `48×48` v1.2.3 tactile skeuomorphic
//!   [`FileTileIcon`] tiles with fixed `82px` width + `4px` gap and smooth
//!   `240ms` Plan A FLIP column-reflow glide.
//! - Clean headerless `List` view (`Name` | `Date` | `Size`) using `18×18`
//!   v1.2.3 [`FileTileIcon`] icons on pure canvas ground with hover tint.
//! - Recursive search result list showing each match's parent folder path on
//!   the right.
use super::{
    FilesBrowser,
    reflow::GridGeometry,
    state::{collapse_breadcrumbs, format_modified_date},
};
use crate::features::ui_templates as parts;
use crate::theme::visuals;
use crate::{
    features::settings::AdeFilesView,
    localization::{Arg, t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{
            ComputerIdentity, FileTileIcon, Icon, MenuItem, MenuVariant, PopoverMenu, ProductIcon,
            TilePose, overflow_tooltip, spin_period_secs,
        },
        loading::LoadingMark,
        resource_drag::ResourceDrag,
    },
};
use chrono::Local;
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use po_ui_templates::surface::{Region, Slot};
use std::{path::PathBuf, time::Instant};

impl FilesBrowser {
    /// Only move Search when both rows use the built-in layout. Authored
    /// toolbars keep their slots and never acquire a second search button.
    pub(in crate::app::right_sidebar) fn search_in_header(&self) -> bool {
        self.skin.regions.drawer_header.is_none()
            && self.skin.regions.files_toolbar.is_none()
            && self
                .skin
                .root(Region::Drawer)
                .find(Slot::DrawerHeader)
                .is_some()
            && self
                .skin
                .root(Region::Files)
                .find(Slot::FilesToolbar)
                .is_some()
    }

    pub(in crate::app::right_sidebar) fn search_button(
        browser: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let metrics = visuals::drawer();
        let t = cx.palette();
        let hover = t.drawer_colors().hover;
        let label = tr("ade.files.search");
        gpui_kit::base::Button::new("ade-files-search-toggle")
            .group("ade-files-search-toggle")
            .debug_selector(|| "ade-files-search-toggle".into())
            .accessibility_label(label)
            .tooltip(crate::ui::components::tooltip(label))
            .size(px(metrics.controls.button))
            .flex_none()
            .rounded(px(visuals::corners().field))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover))
            .on_click(move |_, window, cx| {
                browser.update(cx, |s, cx| s.toggle_search(window, cx));
            })
            .child(
                Icon::new("search")
                    .with_size(px(metrics.controls.icon))
                    .stroke(metrics.lines.icon)
                    .color(t.muted)
                    .group_hover_color("ade-files-search-toggle", t.text),
            )
            .into_any_element()
    }

    fn entry_selected(&self, path: &std::path::Path, cx: &App) -> bool {
        let tree = self.session.read(cx).tree();
        tree.selected == path || tree.selection.contains(path)
    }
    /// Only the visible record is rendered. The surrounding hit target keeps
    /// the original path, drag payload, native menu and open operation.
    fn file_card(
        &self,
        name: &str,
        kind: (bool, bool),
        selected: bool,
        info: &str,
        theme: &str,
        pose: Option<TilePose>,
    ) -> Option<AnyElement> {
        let (folder, empty) = kind;
        let root = self.skin.root(Region::FileCard);
        if root.find(Slot::FileItemBody).is_some() {
            return None;
        }
        let children = parts::children(root, |n| {
            Some(match n.slot {
                Slot::FileName => parts::label(n, name.to_owned()),
                Slot::FileInfo if !info.is_empty() => parts::label(n, info.to_owned()),
                Slot::FileIcon => {
                    let size = n
                        .paint
                        .width_px()
                        .map(f32::from)
                        .unwrap_or(if pose.is_some() { 32. } else { 18. });
                    let icon = if folder {
                        FileTileIcon::folder(theme.to_owned()).folder_empty(empty)
                    } else {
                        FileTileIcon::file(name.to_owned(), theme.to_owned())
                    };
                    parts::decorate(
                        n,
                        icon.size_px(size)
                            .pose(pose.unwrap_or(TilePose::REST))
                            .into_any_element(),
                    )
                }
                _ => return None,
            })
        });
        Some(
            parts::group(root)
                .when_some(root.states.hover.map(gpui::rgba), |d, c| {
                    d.hover(move |s| s.bg(c))
                })
                .when_some(
                    root.states.selected.filter(|_| selected).map(gpui::rgba),
                    |d, c| d.bg(c),
                )
                .w_full()
                .overflow_hidden()
                .children(children)
                .into_any_element(),
        )
    }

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

    /// Opens the shared Explorer node context menu at `at` for a file or
    /// folder entry in Icons, List, or Search views.
    fn open_entry_context_menu(
        &mut self,
        path: PathBuf,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.update(cx, |explorer, cx| {
            explorer.open_node_menu_for_path(path, at, cx);
        });
    }

    /// Opens the shared Explorer create menu at `at` for the currently browsed
    /// folder when right-clicking empty canvas space.
    fn open_folder_create_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let parent = self.nav.current.clone();
        self.explorer.update(cx, |explorer, cx| {
            explorer.open_create_menu(parent, crate::app::explorer::MenuAt::Pointer(at), cx);
        });
    }

    pub(super) fn resolve_machine_label(&self, cx: &App) -> String {
        if let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade)
            && let crate::app::sessions::Machine::Remote(device) =
                sessions.read(cx).active_machine()
        {
            return crate::features::hosts::current(cx)
                .and_then(|catalog| {
                    catalog
                        .other_device(&device)
                        .map(|peer| catalog.device_label(peer))
                })
                .unwrap_or_else(|| tr("hosts.settings.others").to_owned());
        }
        let cloud_entries: Vec<(String, String)> = self
            .cloud_catalog
            .as_ref()
            .map(|catalog| {
                let catalog = catalog.read(cx);
                let list = catalog.visible_projects(cx);
                list.into_iter().map(|e| (e.id, e.name)).collect()
            })
            .unwrap_or_default();
        let hosted_project = self.host.read(cx).project.as_deref();
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|(id, _)| id.as_str()).collect();
        let identities =
            if let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) {
                sessions
                    .read(cx)
                    .library()
                    .resolve_computer_identities(&cloud_ids)
            } else {
                crate::app::sessions::Library::default().resolve_computer_identities(&cloud_ids)
            };
        if let Some(project_id) = hosted_project {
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
    pub(super) fn render_page(
        &self,
        view_mode: AdeFilesView,
        root_name: String,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty();
        let (crumb_size, crumb_line) = self
            .skin
            .resolve_drawer()
            .reading
            .map(|reading| reading.at(theme::scale().index()))
            .map_or((ty.left.content, ty.left.line_height), |d| {
                (d.list_name, d.list_line_height)
            });
        let tree_mode = view_mode == AdeFilesView::Tree;
        let colors = t.drawer_colors();
        let hover_bg = colors.hover;
        let sep_color = colors.separator;
        let disabled_fg = colors.disabled;

        let can_back = !tree_mode && self.nav.can_back();
        let can_fwd = !tree_mode && (self.nav.can_forward() || self.forward_file.is_some());

        let back_btn = div()
            .id("ade-files-nav-back")
            .debug_selector(|| "ade-files-nav-back".into())
            .w(px(drawer_metrics.controls.button))
            .h(px(drawer_metrics.controls.button))
            .flex_none()
            .rounded(px(visuals::corners().field))
            .flex()
            .items_center()
            .justify_center()
            .when(can_back, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|s, _, _, cx| s.go_back(cx)))
            })
            .child(
                Icon::new("chevron-left")
                    .with_size(px(drawer_metrics.controls.icon))
                    .stroke(drawer_metrics.lines.icon)
                    .color(if can_back { t.muted } else { disabled_fg }),
            );

        let fwd_btn = div()
            .id("ade-files-nav-forward")
            .debug_selector(|| "ade-files-nav-forward".into())
            .w(px(drawer_metrics.controls.button))
            .h(px(drawer_metrics.controls.button))
            .flex_none()
            .rounded(px(visuals::corners().field))
            .flex()
            .items_center()
            .justify_center()
            .when(can_fwd, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|s, _, _, cx| s.go_forward(cx)))
            })
            .child(
                Icon::new("chevron-right")
                    .with_size(px(drawer_metrics.controls.icon))
                    .stroke(drawer_metrics.lines.icon)
                    .color(if can_fwd { t.muted } else { disabled_fg }),
            );

        let bar = h_flex()
            .id("ade-files-toolbar")
            .debug_selector(|| "ade-files-toolbar".into())
            .w_full()
            .h(px(drawer_metrics.files.toolbar))
            .flex_shrink_0()
            .items_center();

        if self.search_open
            && let Some(input) = self.search_input.clone()
        {
            let find_bg = colors.field;
            let find_box = h_flex()
                .id("ade-files-search-bar")
                .debug_selector(|| "ade-files-search-bar".into())
                .flex_1()
                .min_w_0()
                .h(px(drawer_metrics.files.search))
                .ml(px(visuals::spacing().tight))
                .mr(px(visuals::spacing().micro))
                .px(px(visuals::spacing().normal))
                .gap(px(visuals::spacing().inline))
                .items_center()
                .rounded(px(visuals::corners().field))
                .bg(find_bg)
                .child(
                    Icon::new("search")
                        .with_size(px(drawer_metrics.controls.small_icon))
                        .stroke(drawer_metrics.lines.icon)
                        .color(t.ink_tertiary()),
                )
                .child(div().flex_1().min_w_0().child(input))
                .child(
                    div()
                        .id("ade-files-search-close")
                        .debug_selector(|| "ade-files-search-close".into())
                        .flex_none()
                        .px(px(visuals::spacing().tight))
                        .py(px(visuals::spacing().stroke))
                        .rounded(px(visuals::corners().chip))
                        .text_size(px(ty.right.micro))
                        .line_height(px(ty.right.micro_line_height))
                        .text_color(t.muted)
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(hover_bg).text_color(t.text))
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.close_search(window, cx);
                        }))
                        .child("Esc"),
                );
            return vec![
                bar.child(back_btn)
                    .child(fwd_btn)
                    .child(find_box)
                    .into_any_element(),
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(body)
                    .into_any_element(),
            ];
        }

        let crumbs = if tree_mode || self.session.read(cx).switching_target().is_some() {
            Vec::new()
        } else {
            self.nav.breadcrumbs()
        };
        let collapsed = collapse_breadcrumbs(&root_name, &crumbs, 3);
        let quiet_root = self.root_repeats_header(cx);

        let mut trail = h_flex()
            .id("ade-files-crumbs")
            .debug_selector(|| "ade-files-crumbs".into())
            .flex_1()
            .min_w_0()
            .ml(px(visuals::spacing().tight))
            .overflow_hidden()
            .items_center()
            .gap(px(visuals::spacing().mark));

        if !collapsed.hidden.is_empty() {
            let hidden_ancestors = collapsed.hidden;
            let host = cx.weak_entity();
            let ellipsis_trigger = gpui_kit::base::Button::new("ade-files-crumb-ellipsis")
                .debug_selector(|| "ade-files-crumb-ellipsis".into())
                .h(px(drawer_metrics.controls.compact))
                .px(px(visuals::spacing().compact))
                .flex_none()
                .rounded(px(visuals::corners().control))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(crumb_size))
                .line_height(px(crumb_line))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .when(self.crumbs_menu_open, |d| d.bg(hover_bg).text_color(t.text))
                .hover(move |s| s.bg(hover_bg).text_color(t.text))
                .child("…");
            let ellipsis_menu = PopoverMenu::new("ade-files-crumb-ellipsis-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(visuals::spacing().tight))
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
                        .min_w(px(drawer_metrics.widths.crumb_menu))
                        .keyboard_navigation();
                    for (label, path) in &hidden_ancestors {
                        let host = host.clone();
                        let path = path.clone();
                        let selector = if path.as_os_str().is_empty() {
                            "ade-files-crumb-menu:root".to_owned()
                        } else {
                            format!(
                                "ade-files-crumb-menu:{}",
                                super::state::selector_path(&path)
                            )
                        };
                        menu = menu.item(
                            MenuItem::new(label.clone())
                                .selector(selector)
                                .product_icon(ProductIcon::Folder)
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
            trail = trail.child(ellipsis_menu).child(
                div()
                    .flex_shrink_0()
                    .text_size(px(crumb_size))
                    .line_height(px(crumb_line))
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
                        .text_size(px(crumb_size))
                        .line_height(px(crumb_line))
                        .text_color(sep_color)
                        .child("›"),
                );
            }
            let is_here = idx == last_idx;
            let is_root = path.as_os_str().is_empty();
            let selector = if is_root {
                "ade-files-crumb:root".to_owned()
            } else {
                format!("ade-files-crumb:{}", super::state::selector_path(&path))
            };
            let id = if is_root {
                ElementId::Name("ade-files-crumb-root".into())
            } else {
                ElementId::NamedInteger("ade-files-crumb".into(), idx as u64)
            };
            let house = is_root && quiet_root;
            let content = if house {
                super::root_crumb_mark("ade-files-crumb-root", label, t.muted, t.text)
            } else {
                label.into_any_element()
            };
            trail = trail.child(
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .when(house, |d| d.group("ade-files-crumb-root"))
                    .min_w(px(drawer_metrics.controls.compact))
                    .when(is_here, |d| {
                        d.flex_shrink_0().max_w(px(drawer_metrics.widths.file_name))
                    })
                    .when(!is_here, |d| {
                        d.flex_shrink(1.).max_w(px(drawer_metrics.widths.crumb))
                    })
                    .truncate()
                    .px(px(visuals::spacing().compact))
                    .py(px(visuals::spacing().stroke))
                    .rounded(px(visuals::corners().control))
                    .text_size(px(crumb_size))
                    .line_height(px(crumb_line))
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
                    .child(content),
            );
        }

        let search_btn = || Self::search_button(cx.entity(), cx);
        let root = self.skin.root(Region::Files);
        let switcher = || {
            h_flex()
                .items_center()
                .children(
                    [
                        (
                            AdeFilesView::Grid,
                            "ade-view-grid",
                            "layout-grid",
                            "ade.files.view.icons",
                        ),
                        (
                            AdeFilesView::List,
                            "ade-view-list",
                            "list",
                            "ade.files.view.list",
                        ),
                        (
                            AdeFilesView::Tree,
                            "ade-view-tree",
                            "list-tree",
                            "ade.files.view.outline",
                        ),
                    ]
                    .into_iter()
                    .map(|(mode, id, icon, label)| {
                        gpui_kit::base::Button::new(id)
                            .debug_selector(move || id.into())
                            .accessibility_label(tr(label))
                            .size(px(drawer_metrics.files.view_button))
                            .rounded(px(visuals::corners().button))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(theme::clickable_cursor())
                            .when(view_mode == mode, |d| d.bg(t.selected))
                            .hover(move |d| d.bg(hover_bg))
                            .child(
                                Icon::new(icon)
                                    .with_size(px(drawer_metrics.controls.small_icon))
                                    .color(t.text),
                            )
                            .on_click(cx.listener(move |s, _, _, cx| s.set_view_mode(mode, cx)))
                    }),
                )
                .into_any_element()
        };
        if let Some(render) = self.skin.regions.files_toolbar {
            let mut ui = po_ui_templates::native::FilesToolbarUi {
                inks: parts::inks(&t),
                can_back,
                can_forward: can_fwd,
                back: Some(back_btn.into_any_element()),
                forward: Some(fwd_btn.into_any_element()),
                breadcrumb: Some(trail.into_any_element()),
                search: Some(search_btn()),
                switcher: Some(switcher()),
            };
            let custom = render(&mut ui);
            return vec![
                bar.child(custom).children(ui.search).into_any_element(),
                parts::viewport(
                    root.find(Slot::FileViewport)
                        .expect("validated files viewport"),
                    body,
                ),
            ];
        }
        let mut body = Some(body);
        if root.find(Slot::FilesToolbar).is_some() {
            let mut toolbar = Some(
                bar.child(back_btn)
                    .child(fwd_btn)
                    .child(trail)
                    .when(!self.search_in_header(), |bar| bar.child(search_btn())),
            );
            return parts::children(root, |n| match n.slot {
                Slot::FilesToolbar => Some(
                    n.paint
                        .apply(toolbar.take()?, false)
                        .gap(px(n.gap_px().into()))
                        .into_any_element(),
                ),
                Slot::FileViewport => Some(parts::viewport(n, body.take()?)),
                _ => None,
            });
        }
        let mut back = Some(back_btn.into_any_element());
        let mut forward = Some(fwd_btn.into_any_element());
        let mut crumbs = Some(trail.into_any_element());
        let mut search = Some(search_btn());
        parts::children(root, |n| {
            let control = match n.slot {
                Slot::FileViewport => return Some(parts::viewport(n, body.take()?)),
                Slot::Back => back.take()?,
                Slot::Forward => forward.take()?,
                Slot::Breadcrumb => {
                    return Some(
                        n.paint
                            .apply(h_flex().flex_1().min_w_0(), false)
                            .child(crumbs.take()?)
                            .into_any_element(),
                    );
                }
                Slot::Search => search.take()?,
                Slot::ViewSwitcher => switcher(),
                _ => return None,
            };
            Some(parts::decorate(n, control))
        })
    }

    /// View 1 (`Icons` / Grid, `v1.2.3.html` + `ade-files-resize/v1.html` Plan A):
    /// virtualized fixed-pitch (`82px` tile + `4px` gap) icon grid using canonical
    /// `48×48` v1.2.3 tactile skeuomorphic [`FileTileIcon`]s.
    ///
    /// - Column count is computed synchronously on this frame from `PaneLayout`
    ///   (zero 1-frame resize lag).
    /// - Extra width below the next column breakpoint stays cleanly on the right
    ///   so icons and horizontal spacing never stretch during drags.
    /// - Crossing a column breakpoint glides visible tiles linearly from their
    ///   previous visual slot to their new slot over `240ms` (`cubic-bezier(0.2,
    ///   0.8, 0.2, 1.0)`), with scroll anchoring and an [`ExitingTilesDecoration`]
    ///   so viewport edges never pop. Reduce Motion snaps immediately.
    pub(super) fn render_grid(
        &mut self,
        now: Instant,
        reduce_motion: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item_count = self.dir_cache.entries.len();
        let card = self.skin.root(Region::FileCard);
        let geometry = GridGeometry {
            width: card
                .paint
                .width_px()
                .map(f32::from)
                .unwrap_or(visuals::files().tile_width),
            pitch: card
                .paint
                .height_px()
                .map(|h| f32::from(h) + 2.)
                .unwrap_or(visuals::files().row_height),
        };
        self.grid_reflow.geometry = geometry;
        let cols = geometry.grid_columns(self.current_grid_width(cx));

        if let Some(prev_cols) = self.grid_reflow.last_cols()
            && prev_cols != cols
        {
            let (old_scroll_top, viewport_h) = {
                let state = self.grid_scroll.0.borrow();
                let offset_y = f32::from(state.base_handle.offset().y);
                let bounds_h = f32::from(state.base_handle.bounds().size.height);
                ((-offset_y).max(0.0), bounds_h.max(0.0))
            };
            let new_scroll_top = geometry.anchored_scroll_top(
                old_scroll_top,
                prev_cols,
                cols,
                item_count,
                viewport_h,
            );
            if (new_scroll_top - old_scroll_top).abs() > 0.25 {
                self.grid_scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(px(0.), px(-new_scroll_top)));
            }
            self.grid_reflow
                .sync_columns(cols, old_scroll_top, new_scroll_top, reduce_motion, now);
        } else {
            self.grid_reflow
                .sync_columns(cols, 0.0, 0.0, reduce_motion, now);
        }

        let row_count = item_count.div_ceil(cols);
        let scroll = self.grid_scroll.clone();
        let reflowing = !reduce_motion && self.grid_reflow.is_animating(now);

        let list = uniform_list(
            "ade-files-grid-scroll",
            row_count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                #[cfg(test)]
                {
                    s.painted_grid_rows += range.len();
                }
                let t = cx.palette();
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
                        .h(px(geometry.pitch))
                        .pb(px(visuals::spacing().micro))
                        .gap(px(visuals::files().column_gap))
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
                            spin_period_secs(&po_contracts::formats::semantic_kind(
                                &name, None, None,
                            ))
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
                        let (dx, dy) = if reduce_motion {
                            (0.0, 0.0)
                        } else {
                            s.grid_reflow.tile_offset(idx, now)
                        };
                        let custom = s.file_card(
                            &entry.name,
                            (entry.folder, entry.folder_empty),
                            s.entry_selected(&entry.path, cx),
                            &entry.size_text,
                            &icon_theme,
                            Some(pose),
                        );
                        let content = if let Some(card) = custom {
                            vec![card]
                        } else {
                            let drawer_ty = s
                                .skin
                                .resolve_drawer()
                                .reading
                                .map(|r| r.at(theme::scale().index()));
                            let (icon_box, label) = grid_tile_visuals(
                                entry.name.clone(),
                                folder,
                                folder_empty,
                                icon_theme.clone(),
                                pose,
                                label_opacity,
                                t.text,
                                drawer_ty,
                            );
                            vec![icon_box, label]
                        };

                        let drag = s.resource_drag(path.clone(), &name, folder, cx);
                        let hover_path = path.clone();
                        let down_path = path.clone();
                        let up_path = path.clone();
                        let context_path = path.clone();
                        row = row.child(
                            v_flex()
                                .id(("ade-files-tile", idx))
                                .debug_selector(move || path_selector.clone())
                                .w(px(geometry.width))
                                .flex_shrink_0()
                                .when(dx.abs() > 0.05 || dy.abs() > 0.05, |d| {
                                    d.relative().left(px(dx)).top(px(dy))
                                })
                                .when(content.len() == 2, |d| {
                                    d.items_center()
                                        .gap(px(visuals::spacing().compact))
                                        .pt(px(visuals::spacing().normal))
                                        .pb(px(visuals::spacing().inline))
                                        .px(px(visuals::spacing().micro))
                                })
                                .rounded(px(visuals::corners().card))
                                .cursor(theme::clickable_cursor())
                                .maybe_tooltip(overflow_tooltip(
                                    name,
                                    theme::ty().left.meta,
                                    geometry.width - 8.,
                                ))
                                .on_hover(cx.listener(move |s, hovered: &bool, _, cx| {
                                    s.on_tile_hover(&hover_path, *hovered, spin_period, cx);
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, cx| {
                                        s.on_tile_press(&down_path, true, cx);
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        s.open_entry_context_menu(
                                            context_path.clone(),
                                            e.position,
                                            cx,
                                        );
                                    }),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, cx| {
                                        s.on_tile_press(&up_path, false, cx);
                                    }),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.trigger_tile_open(path.clone(), folder, cx);
                                }))
                                .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                                .children(content),
                        );
                    }
                    rows.push(row.into_any_element());
                }
                rows
            }),
        )
        .size_full()
        .px(px(visuals::files().grid_inset))
        .pt(px(visuals::files().grid_top))
        .pb(px(visuals::files().grid_bottom))
        .track_scroll(&scroll)
        .when(reflowing, |list| {
            list.with_decoration(ExitingTilesDecoration {
                browser: cx.entity(),
                cols,
                now,
            })
        });

        let t = cx.palette();
        let takes_files = self.explorer.read(cx).takes_files(cx);
        let drop_target = self.nav.current.clone();
        let official = crate::features::ui_templates::official();
        let measure = [Region::Drawer, Region::Files]
            .into_iter()
            .any(|r| self.skin.layout(r) != official.layout(r));
        let browser = cx.weak_entity();
        div()
            .id("ade-files-grid")
            .debug_selector(|| "ade-files-grid".into())
            .relative()
            .size_full()
            .when(measure, |d| {
                d.child(
                    canvas(
                        move |bounds, _, cx| {
                            let width = f32::from(bounds.size.width);
                            let _ = browser.update(cx, |s, cx| {
                                if width > 0. && s.grid_width != Some(width) {
                                    s.grid_width = Some(width);
                                    cx.notify();
                                }
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(
                div()
                    .size_full()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, e: &MouseDownEvent, _, cx| {
                            s.open_folder_create_menu(e.position, cx);
                        }),
                    )
                    .when(takes_files, |d| {
                        d.drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(t.hover))
                            .on_drop(cx.listener(move |s, paths: &ExternalPaths, _, cx| {
                                cx.stop_propagation();
                                s.explorer.update(cx, |e, cx| {
                                    e.drop_external(paths.paths(), &drop_target, cx);
                                });
                            }))
                    })
                    .child(list),
            )
            .child(crate::ui::scrollbar::vertical(
                "ade-files-grid-scrollbar",
                &scroll,
            ))
            .child(self.explorer.read(cx).context_menu_host())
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
                let ty = theme::ty();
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
                    let context_path = path.clone();
                    let custom = s.file_card(
                        &name,
                        (folder, folder_empty),
                        s.entry_selected(&path, cx),
                        &([date_text.clone(), size_text.clone()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ·  ")),
                        &icon_theme,
                        None,
                    );
                    let height = s
                        .skin
                        .root(Region::FileCard)
                        .paint
                        .height_px()
                        .map(f32::from)
                        .unwrap_or(visuals::files().list_height);
                    rows.push(
                        h_flex()
                            .id(("ade-files-row", idx))
                            .debug_selector(move || path_selector.clone())
                            .w_full()
                            .h(px(height))
                            .when(custom.is_none(), |d| {
                                let style = s.skin.root(Region::FileCard);
                                style.paint.apply(d, false).gap(px(style.gap_px().into()))
                            })
                            .items_center()
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.activate_entry(path.clone(), folder, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    s.open_entry_context_menu(context_path.clone(), e.position, cx);
                                }),
                            )
                            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .map(|row| {
                                if let Some(card) = custom {
                                    row.child(card)
                                } else {
                                    row.child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(visuals::spacing().normal))
                                            .child(
                                                div()
                                                    .w(px(visuals::files().icon))
                                                    .h(px(visuals::drawer().controls.label))
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(t.muted)
                                                    .child(if folder {
                                                        FileTileIcon::folder(icon_theme.clone())
                                                            .folder_empty(folder_empty)
                                                            .size_px(visuals::files().icon)
                                                            .into_any_element()
                                                    } else {
                                                        FileTileIcon::file(
                                                            name.clone(),
                                                            icon_theme.clone(),
                                                        )
                                                        .size_px(visuals::files().icon)
                                                        .into_any_element()
                                                    }),
                                            )
                                            .child({
                                                let drawer_ty = s
                                                    .skin
                                                    .resolve_drawer()
                                                    .reading
                                                    .map(|r| r.at(theme::scale().index()));
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(drawer_ty
                                                        .map_or(ty.left.content, |d| d.list_name)))
                                                    .line_height(px(drawer_ty
                                                        .map_or(ty.left.line_height, |d| {
                                                            d.list_line_height
                                                        })))
                                                    .text_color(t.text)
                                                    .child(name)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w(px(visuals::files().date_width))
                                            .flex_none()
                                            .truncate()
                                            .text_size(px(ty.left.meta))
                                            .line_height(px(ty.right.caption_line_height))
                                            .text_color(t.muted)
                                            .child(date_text),
                                    )
                                    .child(
                                        div()
                                            .w(px(visuals::files().size_width))
                                            .flex_none()
                                            .text_right()
                                            .text_size(px(ty.left.meta))
                                            .line_height(px(ty.right.caption_line_height))
                                            .text_color(t.muted)
                                            .child(size_text),
                                    )
                                }
                            })
                            .into_any_element(),
                    );
                }
                rows
            }),
        )
        .size_full()
        .px(px(visuals::spacing().normal))
        .pt(px(visuals::spacing().tight))
        .pb(px(visuals::spacing().panel))
        .track_scroll(&scroll);

        let t = cx.palette();
        let takes_files = self.explorer.read(cx).takes_files(cx);
        let drop_target = self.nav.current.clone();
        div()
            .id("ade-files-list")
            .debug_selector(|| "ade-files-list".into())
            .relative()
            .size_full()
            .child(
                div()
                    .size_full()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, e: &MouseDownEvent, _, cx| {
                            s.open_folder_create_menu(e.position, cx);
                        }),
                    )
                    .when(takes_files, |d| {
                        d.drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(t.hover))
                            .on_drop(cx.listener(move |s, paths: &ExternalPaths, _, cx| {
                                cx.stop_propagation();
                                s.explorer.update(cx, |e, cx| {
                                    e.drop_external(paths.paths(), &drop_target, cx);
                                });
                            }))
                    })
                    .child(list),
            )
            .child(crate::ui::scrollbar::vertical(
                "ade-files-list-scrollbar",
                &scroll,
            ))
            .child(self.explorer.read(cx).context_menu_host())
            .into_any_element()
    }

    /// Recursive search matches (`v3.1.html` "搜索中"): virtualized list with
    /// file/folder icon + name on the left, muted parent breadcrumb (`where`)
    /// right-aligned on the right.
    pub(super) fn render_search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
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
                let ty = theme::ty();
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
                    let context_path = path.clone();
                    let custom = s.file_card(
                        &name,
                        (folder, folder_empty),
                        s.entry_selected(&path, cx),
                        &(location.clone()),
                        &icon_theme,
                        None,
                    );
                    let height = s
                        .skin
                        .root(Region::FileCard)
                        .paint
                        .height_px()
                        .map(f32::from)
                        .unwrap_or(visuals::files().list_height);
                    rows.push(
                        h_flex()
                            .id(("ade-files-search-row", idx))
                            .debug_selector(move || path_selector.clone())
                            .w_full()
                            .h(px(height))
                            .when(custom.is_none(), |d| {
                                let style = s.skin.root(Region::FileCard);
                                style.paint.apply(d, false).gap(px(style.gap_px().into()))
                            })
                            .items_center()
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| s.bg(t.hover))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.activate_entry(path.clone(), folder, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    s.open_entry_context_menu(context_path.clone(), e.position, cx);
                                }),
                            )
                            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .map(|row| {
                                if let Some(card) = custom {
                                    row.child(card)
                                } else {
                                    row.child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(visuals::spacing().normal))
                                            .child(
                                                div()
                                                    .w(px(visuals::files().icon))
                                                    .h(px(drawer_metrics.controls.label))
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(t.muted)
                                                    .child(if folder {
                                                        FileTileIcon::folder(icon_theme.clone())
                                                            .folder_empty(folder_empty)
                                                            .size_px(visuals::files().icon)
                                                            .into_any_element()
                                                    } else {
                                                        FileTileIcon::file(
                                                            name.clone(),
                                                            icon_theme.clone(),
                                                        )
                                                        .size_px(visuals::files().icon)
                                                        .into_any_element()
                                                    }),
                                            )
                                            .child({
                                                let drawer_ty = s
                                                    .skin
                                                    .resolve_drawer()
                                                    .reading
                                                    .map(|r| r.at(theme::scale().index()));
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(drawer_ty
                                                        .map_or(ty.left.content, |d| d.list_name)))
                                                    .line_height(px(drawer_ty
                                                        .map_or(ty.left.line_height, |d| {
                                                            d.list_line_height
                                                        })))
                                                    .text_color(t.text)
                                                    .child(name)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .max_w(px(drawer_metrics.widths.search_location))
                                            .truncate()
                                            .text_size(px(ty.right.micro))
                                            .line_height(px(ty.right.micro_line_height))
                                            .text_color(t.muted)
                                            .child(location),
                                    )
                                }
                            })
                            .into_any_element(),
                    );
                }
                rows
            }),
        )
        .size_full()
        .px(px(visuals::spacing().normal))
        .pt(px(visuals::spacing().tight))
        .pb(px(visuals::spacing().panel))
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
            .child(self.explorer.read(cx).context_menu_host())
            .into_any_element()
    }

    pub(super) fn file_notice(&self, body: AnyElement) -> AnyElement {
        if self.skin.custom(Region::FileState).is_none() {
            return body;
        }
        self.skin
            .page(Region::FileState, [(Slot::NoticeBody, body)])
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

        self.file_notice(
            div()
                .id("ade-files-switching")
                .debug_selector(|| "ade-files-switching".into())
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(LoadingMark::pane("ade-files-switching-loading").label(status))
                .into_any_element(),
        )
    }

    pub(super) fn render_switching_error(&self, err: String, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty();
        self.file_notice(
            v_flex()
                .id("ade-files-switching-error")
                .debug_selector(|| "ade-files-switching-error".into())
                .size_full()
                .items_center()
                .justify_center()
                .p(px(visuals::spacing().outer))
                .gap(px(visuals::spacing().normal))
                .child(
                    div()
                        .max_w(px(visuals::drawer().widths.message))
                        .text_center()
                        .text_size(px(ty.right.meta))
                        .line_height(px(ty.right.meta_line_height))
                        .text_color(t.danger)
                        .child(err),
                )
                .into_any_element(),
        )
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
        let ty = theme::ty();
        if loading {
            return self.file_notice(
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(LoadingMark::pane("ade-files-loading").label(tr("ade.files.loading")))
                    .into_any_element(),
            );
        }
        if let Some(err) = error {
            let retry_path = self.nav.current.clone();
            let retry = div()
                .id("ade-files-retry")
                .px(px(visuals::spacing().content))
                .py(px(visuals::spacing().tight))
                .rounded(px(visuals::corners().button))
                .bg(t.hover)
                .text_size(px(ty.right.caption))
                .line_height(px(ty.right.caption_line_height))
                .text_color(t.text)
                .cursor(theme::clickable_cursor())
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.retry_current_folder(&retry_path, cx);
                }))
                .child(tr("common.action.retry"))
                .debug_selector(|| "ade-files-retry".into())
                .into_any_element();
            let detail = div()
                .max_w(px(visuals::drawer().widths.message))
                .text_center()
                .text_size(px(ty.right.meta))
                .line_height(px(ty.right.meta_line_height))
                .text_color(t.danger)
                .child(err)
                .into_any_element();
            if self.skin.custom(Region::FileState).is_some() {
                return self
                    .skin
                    .page(
                        Region::FileState,
                        [(Slot::NoticeBody, detail), (Slot::NoticeAction, retry)],
                    )
                    .into_any_element();
            }
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(visuals::spacing().outer))
                .gap(px(visuals::spacing().normal))
                .child(detail)
                .child(retry)
                .into_any_element();
        }
        if !filtered {
            return self.render_empty_state(self.nav.current.clone(), cx);
        }
        self.file_notice(
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(visuals::spacing().outer))
                .child(
                    div()
                        .text_size(px(ty.right.meta))
                        .line_height(px(ty.right.meta_line_height))
                        .text_color(t.subtle)
                        .child(tr("ade.files.noMatches")),
                )
                .into_any_element(),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn grid_tile_visuals(
    name: String,
    folder: bool,
    folder_empty: bool,
    icon_theme: String,
    pose: TilePose,
    label_opacity: f32,
    text_color: Rgba,
    drawer_ty: Option<po_theme::visuals::DrawerType>,
) -> (AnyElement, AnyElement) {
    let art = if folder {
        FileTileIcon::folder(icon_theme)
            .folder_empty(folder_empty)
            .size_px(visuals::files().tile_icon)
            .pose(pose)
            .into_any_element()
    } else {
        FileTileIcon::file(name.clone(), icon_theme)
            .size_px(visuals::files().tile_icon)
            .pose(pose)
            .into_any_element()
    };
    let icon_box = div()
        .h(px(visuals::drawer().files.tile_art))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(art)
        .into_any_element();
    let ty = theme::ty();
    let label = div()
        .w_full()
        .px(px(visuals::spacing().micro))
        .truncate()
        .text_center()
        .text_size(px(drawer_ty.map_or(ty.left.meta, |d| d.tile_name)))
        .line_height(px(
            drawer_ty.map_or(ty.right.caption_line_height, |d| d.tile_line_height)
        ))
        .text_color(text_color)
        .opacity(label_opacity)
        .child(name)
        .into_any_element();
    (icon_box, label)
}

/// Paints tiles whose destination row was pushed just past `uniform_list`'s
/// `visible_range` during a `240ms` narrowing reflow (e.g. `5 -> 4` cols) while
/// they are still visually gliding out of the clipped viewport.
struct ExitingTilesDecoration {
    browser: Entity<FilesBrowser>,
    cols: usize,
    now: Instant,
}

impl UniformListDecoration for ExitingTilesDecoration {
    fn compute(
        &self,
        visible_range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        scroll_offset: Point<Pixels>,
        _item_height: Pixels,
        _item_count: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let s = self.browser.read(cx);
        let entries = &s.dir_cache.entries;
        let item_count = entries.len();
        let rendered_start = visible_range
            .start
            .saturating_mul(self.cols)
            .min(item_count);
        let rendered_end = visible_range.end.saturating_mul(self.cols).min(item_count);
        let scroll_top = (-f32::from(scroll_offset.y)).max(0.0);
        let viewport_h = f32::from(bounds.size.height)
            + visuals::files().grid_top
            + visuals::files().grid_bottom;

        let exiting = s.grid_reflow.exiting_tiles(
            rendered_start..rendered_end,
            item_count,
            viewport_h,
            scroll_top,
            self.now,
        );
        if exiting.is_empty() {
            return div().into_any_element();
        }

        let t = cx.palette();
        let icon_theme = s.preferences.read(cx).state.file_icon_theme.clone();
        let geometry = s.grid_reflow.geometry;
        let mut layer = div().relative().size_full();

        for (idx, cur_x, cur_y) in exiting {
            let Some(entry) = entries.get(idx) else {
                continue;
            };
            let pose = s.tile_motions.pose(&entry.path, self.now);
            let custom = s.file_card(
                &entry.name,
                (entry.folder, entry.folder_empty),
                s.entry_selected(&entry.path, cx),
                &entry.size_text,
                &icon_theme,
                Some(pose),
            );
            let content = if let Some(card) = custom {
                vec![card]
            } else {
                let drawer_ty = s
                    .skin
                    .resolve_drawer()
                    .reading
                    .map(|r| r.at(theme::scale().index()));
                let (icon_box, label) = grid_tile_visuals(
                    entry.name.clone(),
                    entry.folder,
                    entry.folder_empty,
                    icon_theme.clone(),
                    pose,
                    pose.label_opacity(),
                    t.text,
                    drawer_ty,
                );
                vec![icon_box, label]
            };

            layer = layer.child(
                v_flex()
                    .absolute()
                    .left(px(cur_x))
                    .top(px(cur_y))
                    .w(px(geometry.width))
                    .when(content.len() == 2, |d| {
                        d.items_center()
                            .gap(px(visuals::spacing().compact))
                            .pt(px(visuals::spacing().normal))
                            .pb(px(visuals::spacing().inline))
                            .px(px(visuals::spacing().micro))
                    })
                    .rounded(px(visuals::corners().card))
                    .children(content),
            );
        }

        layer.into_any_element()
    }
}
