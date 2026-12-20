//! Tree rows (`.tree-row`) and the list-end "New" row
//! (`desktop-explorer-list-end-create`).
use super::*;
use crate::{
    localization::tf,
    ui::components::{FileIcon, Icon, RowActionButton, RowVariant, SidebarRow},
};
use gpui_kit::{
    base::{Disableable as _, Selectable as _},
    component::Sizable as _,
};

/// Entries being dragged from the Explorer.
pub(in crate::app) use crate::ui::resource_drag::ResourceDrag as DragNodes;

impl Explorer {
    /// OS files dropped on `target`: imported, unless they are this
    /// project's own entries coming back from a drag that left the window
    /// (`resource-drag-session-service`'s internal drop), which move.
    /// `onImportFiles`: whether files from outside can come into this
    /// workspace (a read-only one takes none, and says so by offering none).
    pub(in crate::app) fn takes_files(&self, cx: &App) -> bool {
        self.session
            .read(cx)
            .workspace()
            .is_some_and(|ws| ws.capabilities().import)
    }
    pub(in crate::app) fn drop_external(
        &mut self,
        paths: &[PathBuf],
        target: &Path,
        cx: &mut Context<Self>,
    ) {
        if !self.takes_files(cx) {
            return;
        }
        let root = self
            .session
            .read(cx)
            .workspace()
            .and_then(|w| w.local_root());
        let own = crate::platform::drag_out::own_files()
            .filter(|own| own.as_slice() == paths)
            .zip(root)
            .and_then(|(own, root)| {
                own.iter()
                    .map(|p| p.strip_prefix(root).ok().map(Path::to_path_buf))
                    .collect::<Option<Vec<_>>>()
            });
        self.session.update(cx, |session, cx| match own {
            Some(entries) => session.move_into(&entries, target, cx),
            None => session.run_op(FileOp::Import(paths.to_vec(), target.into()), cx),
        })
    }
    /// Entries dragged past the window's edge (`useResourceDragExport`):
    /// the system's own session takes over with the files, which another
    /// app can copy; when it ends wherever it is dropped, so does the drag
    /// here. A Cloud project's entries have no files to carry.
    pub(super) fn drag_left_window(
        &mut self,
        drag: &DragNodes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drag.native.get() {
            return;
        }
        let Some(files) = drag.local_paths() else {
            return;
        };
        let (ended, end) = async_channel::bounded(1);
        let native = crate::platform::drag_out::begin_files(window, &files, move || {
            let _ = ended.try_send(());
        });
        if !native {
            return;
        }
        drag.native.set(true);
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            if end.recv().await.is_ok() {
                let _ = handle.update(cx, |_, window, cx| cx.stop_active_drag(window));
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tree_stride(&self) -> f32 {
        self.drawer_skin
            .as_ref()
            .and_then(|skin| {
                skin.root(po_ui_templates::surface::Region::FileTree)
                    .paint
                    .height_px()
            })
            .map_or_else(theme::sidebar_stride, |h| f32::from(h) + 2.)
    }

    /// One stride of the virtual list: a row inside its 1px block margins
    /// (`uniform_list` measures items without their margins), offset or
    /// clipped while the disclosure motion runs. `ghosts`: this slot also
    /// paints the rows that just went away.
    pub(super) fn explorer_row(
        &mut self,
        index: usize,
        ghosts: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stride = self.tree_stride();
        let item = self.session.read(cx).tree().rows.get(index).cloned();
        let (row, frame) = match item {
            Some(item) => (self.tree_row(index, item, cx), self.motion.row(index)),
            None => (self.list_end_row(cx), self.motion.list_end()),
        };
        let ghosts = if ghosts {
            self.ghost_rows(index, cx)
        } else {
            vec![]
        };
        div()
            .relative()
            .w_full()
            .h(px(stride))
            .child(
                div()
                    .w_full()
                    .h(px(stride))
                    .when(frame.offset != 0., |d| d.relative().top(px(frame.offset)))
                    // `clip-path: inset(0 0 x 0)`: revealed from the top.
                    .when_some(frame.reveal, |d, share| {
                        d.h(px(stride * share)).overflow_hidden()
                    })
                    .child(row),
            )
            .children(ghosts)
            .into_any_element()
    }
    /// Rows that just went away, in their old slots from `anchor` to the end
    /// of the viewport, each clipped to its remaining share (inert).
    fn ghost_rows(&self, anchor: usize, cx: &App) -> Vec<AnyElement> {
        let stride = self.tree_stride();
        let slots = (self.host.frame.h / stride).ceil() as usize + 2;
        self.motion
            .ghosts(anchor.saturating_sub(1)..anchor + slots)
            .into_iter()
            .map(|(ghost, visible)| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px((ghost.index as f32 - anchor as f32) * stride))
                    .h(px(stride * visible))
                    .overflow_hidden()
                    .child(div().h(px(stride)).child(self.row_body(
                        ("tree-ghost", ghost.index),
                        &ghost.row,
                        None,
                        cx,
                    )))
                    .into_any_element()
            })
            .collect()
    }
    /// What a tree row shows: disclosure marker or file glyph, indent guides,
    /// name and the disambiguating extension. `turn`: the marker's progress
    /// from closed (0) to open (1) while it animates.
    fn row_body(
        &self,
        id: impl Into<ElementId>,
        item: &crate::model::Row,
        turn: Option<f32>,
        cx: &App,
    ) -> SidebarRow {
        let t = cx.palette();
        let icon_theme = self.preferences.read(cx).state.file_icon_theme.clone();
        let width = self.host.frame.w - 2. * metric::SIDEBAR_ROW_LEFT_GAP;
        let cut = matches!(self.session.read(cx).clipboard(), Some(FileClipboard::Cut(p)) if p.contains(&item.path));
        let mut row = SidebarRow::new(id)
            .dimmed(cut)
            .indent((item.depth as f32 * metric::TREE_INDENT).min((width - 64.).max(0.)));
        let show_file_icons = self.preferences.read(cx).state.show_file_icons;
        if let Some(root) = self
            .drawer_skin
            .as_ref()
            .and_then(|skin| skin.custom(po_ui_templates::surface::Region::FileTree))
        {
            use crate::features::ui_templates as parts;
            use po_ui_templates::surface::Slot;
            let elements = parts::children(root, |n| {
                Some(match n.slot {
                    Slot::TreeIndent => {
                        let indent = n
                            .paint
                            .width_px()
                            .map(f32::from)
                            .unwrap_or(metric::TREE_INDENT);
                        div()
                            .w(px((item.depth as f32 * indent).min((width - 64.).max(0.))))
                            .flex_none()
                            .into_any_element()
                    }
                    Slot::Expand if item.folder => {
                        let open = turn.unwrap_or(if item.expanded { 1. } else { 0. });
                        parts::decorate(
                            n,
                            Icon::product(crate::ui::components::ProductIcon::Disclosure)
                                .rotate(open * std::f32::consts::FRAC_PI_2)
                                .xsmall()
                                .into_any_element(),
                        )
                    }
                    Slot::FileIcon if show_file_icons => {
                        let icon = if item.folder {
                            FileIcon::folder(icon_theme.clone())
                        } else {
                            FileIcon::file(item.name.clone(), icon_theme.clone())
                        };
                        parts::decorate(
                            n,
                            div()
                                .debug_selector(|| {
                                    format!("tree-row-glyph:{}", item.path.display())
                                })
                                .child(icon)
                                .into_any_element(),
                        )
                    }
                    Slot::FileName => div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| format!("tree-row-name:{}", item.path.display()))
                        .child(parts::label(n, item.display.clone()))
                        .into_any_element(),
                    Slot::FileInfo => parts::label(n, item.extension.clone()?),
                    _ => return None,
                })
            });
            let tree = &self.session.read(cx).tree();
            let selected = !self.host.screen_active
                && (tree.selected == item.path || tree.selection.contains(&item.path));
            let mut styled = root.paint.apply(row.indent(0.), false);
            if let Some(color) = root.states.selected.filter(|_| selected).map(gpui::rgba) {
                styled = styled.bg(color);
            }
            if let Some(color) = root.states.hover.map(gpui::rgba) {
                styled = styled.hover_tint(color);
            }
            return styled.child(
                div()
                    .flex()
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .overflow_hidden()
                    .when(root.slot == Slot::Column, |d| d.flex_col())
                    .gap(px(root.gap_px() as f32))
                    .when(cut, |d| d.opacity(0.48))
                    .children(elements),
            );
        }
        // `TreeDisclosureMarker` (12px, opacity .82), turning with the
        // disclosure for folders (arrow replaces folder glyph in Tree view),
        // or the file glyph for files.
        row = if item.folder {
            let marker = match turn {
                Some(turn) => Icon::product(crate::ui::components::ProductIcon::Disclosure)
                    .rotate(turn * std::f32::consts::FRAC_PI_2),
                None if item.expanded => {
                    Icon::product(crate::ui::components::ProductIcon::Disclosure)
                        .rotate(std::f32::consts::FRAC_PI_2)
                }
                None => Icon::product(crate::ui::components::ProductIcon::Disclosure),
            };
            row.icon(marker.xsmall().opacity(0.82))
        } else {
            // The TS visibility rule keeps the icon slot and only hides its glyph.
            row.leading(
                div()
                    .debug_selector(|| format!("tree-row-glyph:{}", item.path.display()))
                    .when(show_file_icons, |d| {
                        d.child(FileIcon::file(item.name.clone(), icon_theme))
                    }),
            )
        };
        // Indent guides through the row's 1px margins.
        let levels = item
            .depth
            .min(((width - 40.).max(0.) / metric::TREE_INDENT) as usize);
        row = row.children((0..levels).map(|level| {
            div()
                .absolute()
                .top(px(-1.))
                .bottom(px(-1.))
                .left(px(metric::TREE_ROW_CONTENT_LEFT
                    + metric::SIDEBAR_ICON_SLOT / 2.
                    + level as f32 * metric::TREE_INDENT))
                .w(px(1.))
                .bg(t.guide)
        }));
        row.when_some(
            self.drawer_reading.map(|r| r.at(theme::scale().index())),
            |row, ty| {
                row.text_size(px(ty.list_name))
                    .line_height(px(ty.list_line_height))
            },
        )
        .child(
            div()
                .debug_selector(|| format!("tree-row-name:{}", item.path.display()))
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap(px(5.))
                .when(cut, |d| d.opacity(0.48))
                .child(div().min_w_0().truncate().child(item.display.clone()))
                .children(item.extension.clone().map(|ext| {
                    // `.tree-label-extension` with its `· ` prefix.
                    div()
                        .flex_shrink_0()
                        .text_size(px(theme::ty().left.meta))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.subtle)
                        .child(format!("· {ext}"))
                })),
        )
    }
    /// `ExplorerTreeMetaRow` with a retry path: the failed folder's line,
    /// indented one step past its children (`--depth` + one indent), the
    /// failure in danger and Retry in the text colour.
    fn status_row(
        &mut self,
        index: usize,
        item: crate::model::Row,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let width = self.host.frame.w - 2. * metric::SIDEBAR_ROW_LEFT_GAP;
        let indent = ((item.depth + 1) as f32 * metric::TREE_INDENT).min((width - 64.).max(0.));
        let folder = item.status_of().map(PathBuf::from).unwrap_or_default();
        div()
            .id(("tree-status-row", index))
            .flex()
            .items_center()
            .mx(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .my(px(1.))
            .h(px(theme::control()))
            .pl(px(metric::SIDEBAR_ROW_CONTENT_LEFT + indent))
            .pr(px(metric::SIDEBAR_ROW_CONTENT_RIGHT))
            .gap(px(8.))
            .min_w_0()
            .text_size(px(theme::ty().left.meta))
            .font_weight(FontWeight(520.))
            .text_color(t.subtle)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.danger)
                    .child(SharedString::from(item.error.clone().unwrap_or_default())),
            )
            .child(
                div()
                    .id(("tree-row-retry", index))
                    .flex_shrink_0()
                    .px(px(4.))
                    .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                    .text_color(t.text)
                    .hover(move |d| d.bg(t.hover))
                    .cursor(theme::clickable_cursor())
                    .child(tr("common.action.retry"))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.session
                            .update(cx, |session, cx| session.retry_folder(&folder, cx));
                    })),
            )
            .into_any_element()
    }
    fn file_presence(
        &self,
        index: usize,
        relative: &std::path::Path,
        cx: &App,
    ) -> Option<crate::ui::components::FilePresence> {
        use crate::ui::components::{FilePresence, PresenceVariant};
        if !self
            .preferences
            .read(cx)
            .state
            .agent_file_activity_indicators
        {
            return None;
        }
        let root = self.session.read(cx).workspace()?.local_root()?;
        let store = crate::features::agent_presence::store(cx)?;
        let projection = store
            .read(cx)
            .projection(&self.presence_owner, root, relative)?;
        Some(
            FilePresence::new(
                ("tree-row-presence", index),
                PresenceVariant::Explorer,
                projection.primary.provider,
            )
            .reading(projection.primary.reading)
            .active(projection.primary.active)
            .more(projection.additional),
        )
    }
    fn tree_row(
        &mut self,
        index: usize,
        item: crate::model::Row,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if item.status {
            return self.status_row(index, item, cx);
        }
        let t = cx.palette();
        let session = self.session.read(cx);
        let tree = session.tree();
        let selected = !self.host.screen_active
            && (tree.selected == item.path || tree.selection.contains(&item.path));
        let drag_paths = if tree.selection.contains(&item.path) {
            tree.selected_roots()
        } else {
            vec![item.path.clone()]
        };
        // Only a selection drags another row than this one: the rest need
        // no scan of every row.
        let single_file = drag_paths.len() == 1
            && if drag_paths[0] == item.path {
                !item.folder
            } else {
                tree.rows
                    .iter()
                    .any(|row| row.path == drag_paths[0] && !row.folder)
            };
        let workspace = session.workspace().cloned();
        let lit = self
            .menu
            .as_ref()
            .and_then(|menu| menu.row_trigger(&item.path));
        let turn = self.motion.disclosure(index);
        let mut row = self
            .row_body(("tree-row", index), &item, turn, cx)
            .selected(selected)
            .open(lit.is_some());
        // `.tree-row-actions`: "+" on folders, then "⋮".
        if item.folder {
            let parent = item.path.clone();
            row = row.action(
                self.menu_trigger(
                    ("row-create-menu", index),
                    MenuAt::Row(item.path.clone(), RowTrigger::Create),
                    RowActionButton::new(("row-create", index), Icon::new("plus").stroke(2.))
                        .label(tr("workspace.node.createNew"))
                        .no_tooltip()
                        .open(lit == Some(RowTrigger::Create)),
                    move |s, cx| {
                        let at = MenuAt::Row(parent.clone(), RowTrigger::Create);
                        s.open_create_menu(parent.clone(), at, cx)
                    },
                    cx,
                ),
            );
        }
        // `AgentFilePresence variant="explorer"` on local files.
        if !item.folder
            && let Some(presence) = self.file_presence(index, &item.path, cx)
        {
            row = row.presence(presence);
        }
        let path = item.path.clone();
        row = row.action(
            self.menu_trigger(
                ("row-more-menu", index),
                MenuAt::Row(item.path.clone(), RowTrigger::More),
                RowActionButton::more(("row-more", index))
                    .label(tr("workspace.node.moreActions"))
                    .no_tooltip()
                    .open(lit == Some(RowTrigger::More)),
                move |s, cx| {
                    s.open_node_menu(index, MenuAt::Row(path.clone(), RowTrigger::More), cx)
                },
                cx,
            ),
        );

        let drag_label: SharedString = if drag_paths.len() > 1 {
            tf(
                "workspace.node.copyItems",
                &[("count", drag_paths.len().into())],
            )
            .into()
        } else {
            item.name.clone().into()
        };
        let drop_target = if item.folder {
            item.path.clone()
        } else {
            parent_of(&item.path)
        };
        let import_target = drop_target.clone();
        // `onImportFiles`: files from outside are offered only where they
        // can come in.
        let drop_files = self.takes_files(cx).then(|| {
            cx.listener(move |s, paths: &ExternalPaths, _, cx| {
                s.drop_external(paths.paths(), &import_target, cx)
            })
        });
        row.on_click(
            cx.listener(move |s, e: &ClickEvent, w, cx| s.click_row(index, e.modifiers(), w, cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s.open_node_menu(index, MenuAt::Pointer(e.position), cx)
            }),
        )
        .on_drag(
            DragNodes {
                single_file,
                paths: drag_paths,
                label: drag_label,
                workspace,
                native: Default::default(),
            },
            |drag, _, _, cx| cx.new(|_| drag.clone()),
        )
        .drag_over::<DragNodes>(move |s, _, _, _| s.bg(theme::alpha(t.accent, 0.18)))
        .on_drop(cx.listener(move |s, drag: &DragNodes, _, cx| {
            s.session.update(cx, |session, cx| {
                if drag.belongs_to(&session.workspace().cloned()) {
                    session.move_into(&drag.paths, &drop_target, cx)
                }
            })
        }))
        .when_some(drop_files, |d, drop_files| {
            d.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(theme::alpha(t.accent, 0.18)))
                .on_drop(drop_files)
        })
        .into_any_element()
    }
    /// The quiet "New" row after the last item; it opens the create menu for
    /// the workspace root, end aligned under the row.
    fn list_end_row(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let enabled =
            self.session.read(cx).capabilities().create && self.preferences.read(cx).loaded;
        let row = SidebarRow::new("explorer-new")
            .variant(RowVariant::Launcher)
            .icon(Icon::new("plus").small().stroke(2.2).opacity(0.76))
            .label(tr("workspace.explorer.new"))
            .disabled(!enabled);
        if !enabled {
            return row.into_any_element();
        }
        self.menu_trigger(
            "explorer-new-menu",
            MenuAt::NewRow,
            row,
            |s, cx| s.open_create_menu(PathBuf::new(), MenuAt::NewRow, cx),
            cx,
        )
        .w_full()
        .into_any_element()
    }
    pub(super) fn click_row(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.session.read(cx).tree().rows.get(index).cloned() else {
            return;
        };
        self.focus.focus(window, cx);
        let (additive, range) = (modifiers.platform, modifiers.shift);
        self.session.update(cx, |session, cx| {
            session.select(&row.path, additive, range, cx)
        });
        if !additive && !range {
            self.open_row(index, cx);
        }
    }
}
