//! Drop feedback while entries or files are dragged over the tree (the drag
//! controller of `ExplorerTree.tsx`, `data-workspace.css`): a folder row
//! takes the drop, or in its lower third its parent does with an insertion
//! line, as a file row always does; a collapsed folder held under the
//! pointer opens; dragged rows fade; files from outside show where they
//! will land. A drop nowhere valid shows nothing and does nothing.
use super::*;
use std::time::Duration;

/// `FOLDER_HOVER_EXPAND_MS`.
const FOLDER_HOVER_EXPAND: Duration = Duration::from_millis(620);
/// `FOLDER_PEER_DROP_ZONE_RATIO`: the lower share of a folder row that
/// drops beside the folder rather than into it.
const FOLDER_PEER_DROP_ZONE: f32 = 0.34;

/// Where a drag over the tree would drop.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DropTarget {
    /// The row under the pointer; `None` for the tree's empty space (the
    /// project's root).
    pub row: Option<PathBuf>,
    /// The folder the entries or files go into.
    pub folder: PathBuf,
    /// Beside the row (`drop-parent-target`): the insertion line under it
    /// instead of the folder fill.
    pub beside: bool,
    pub valid: bool,
    /// Files from outside the app.
    pub import: bool,
}

/// `getDropIntent`: into a folder, or beside the row into its parent (a
/// file row, or a folder row's lower third). `share`: how far down the row
/// the pointer is, from 0 to 1.
pub(super) fn drop_intent(row: &Path, folder: bool, share: f32) -> (PathBuf, bool) {
    if folder && share < 1. - FOLDER_PEER_DROP_ZONE {
        (row.to_path_buf(), false)
    } else {
        (parent_of(row), true)
    }
}
/// `isValidMoveTargetForNodes`: every entry can go there, none into itself
/// or where it already is.
pub(super) fn can_move(paths: &[PathBuf], target: &Path) -> bool {
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| parent_of(path) != target && !target.starts_with(path))
}

impl Explorer {
    /// The target under `position` in the tree at `bounds`: the row by its
    /// place in the virtual list (top padding, scroll, one stride each).
    fn target_at(
        &self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &App,
    ) -> Option<(Option<crate::model::Row>, f32)> {
        if !bounds.contains(&position) {
            return None;
        }
        let session = self.session.read(cx);
        let stride = theme::sidebar_stride();
        let offset = f32::from(session.scroll().0.borrow().base_handle.offset().y);
        let y = f32::from(position.y - bounds.origin.y) - self.list_top - offset;
        let row = (y >= 0.)
            .then(|| (y / stride) as usize)
            .and_then(|index| session.tree().rows.get(index).cloned());
        // A folder's status line takes no drop.
        if row.as_ref().is_some_and(|row| row.status) {
            return None;
        }
        Some((row, y.rem_euclid(stride) / stride))
    }
    /// Entries of this project dragged over the tree.
    pub(super) fn drag_entries_over(
        &mut self,
        event: &DragMoveEvent<DragNodes>,
        cx: &mut Context<Self>,
    ) {
        let drag = event.drag(cx).clone();
        if self.dragging != drag.paths {
            self.dragging = drag.paths.clone();
            cx.notify();
        }
        let target = self
            .target_at(event.event.position, event.bounds, cx)
            .map(|(row, share)| {
                let workspace = self.session.read(cx).workspace().cloned();
                let (folder, beside) = row
                    .as_ref()
                    .map(|row| drop_intent(&row.path, row.folder, share))
                    .unwrap_or_default();
                DropTarget {
                    valid: drag.belongs_to(&workspace) && can_move(&drag.paths, &folder),
                    row: row.map(|row| row.path),
                    folder,
                    beside,
                    import: false,
                }
            });
        self.set_drop_target(target, cx);
    }
    /// Files from outside dragged over the tree.
    pub(super) fn drag_files_over(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        cx: &mut Context<Self>,
    ) {
        let valid = self.takes_files(cx);
        let target = self
            .target_at(event.event.position, event.bounds, cx)
            .map(|(row, share)| {
                let (folder, beside) = row
                    .as_ref()
                    .map(|row| drop_intent(&row.path, row.folder, share))
                    .unwrap_or_default();
                DropTarget {
                    row: row.map(|row| row.path),
                    folder,
                    beside,
                    valid,
                    import: true,
                }
            });
        self.set_drop_target(target, cx);
    }
    fn set_drop_target(&mut self, target: Option<DropTarget>, cx: &mut Context<Self>) {
        if self.drop_target == target {
            return;
        }
        // A collapsed folder held as the drop target opens after a moment.
        let expand = target
            .as_ref()
            .filter(|t| t.valid && !t.beside)
            .and_then(|t| t.row.clone())
            .filter(|row| {
                let tree = self.session.read(cx).tree();
                tree.index_of(row)
                    .is_some_and(|i| tree.rows[i].folder && !tree.rows[i].expanded)
            });
        if self.hover_expand.as_ref().map(|(row, _)| row) != expand.as_ref() {
            self.hover_expand = expand.map(|row| {
                let folder = row.clone();
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(FOLDER_HOVER_EXPAND).await;
                    let _ = this.update(cx, |s, cx| {
                        let held = s.drop_target.as_ref().is_some_and(|t| {
                            t.valid && !t.beside && t.row.as_ref() == Some(&folder)
                        });
                        s.hover_expand = None;
                        if held && cx.has_active_drag() {
                            s.session
                                .update(cx, |session, cx| session.set_expanded(&folder, true, cx));
                        }
                    });
                });
                (row, task)
            });
        }
        self.drop_target = target;
        cx.notify();
    }
    /// The drag ended (dropped here or anywhere else).
    pub(super) fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drop_target.is_some() || !self.dragging.is_empty() || self.hover_expand.is_some() {
            self.drop_target = None;
            self.dragging.clear();
            self.hover_expand = None;
            cx.notify();
        }
    }
    /// Entries dropped on the tree: where the feedback said, if valid.
    pub(super) fn drop_entries(&mut self, drag: &DragNodes, cx: &mut Context<Self>) {
        let target = self.drop_target.take();
        self.end_drag(cx);
        let Some(target) = target.filter(|t| t.valid && !t.import) else {
            return;
        };
        self.session.update(cx, |session, cx| {
            if drag.belongs_to(&session.workspace().cloned()) {
                session.move_into(&drag.paths, &target.folder, cx)
            }
        })
    }
    /// Files dropped on the tree: imported where the feedback said.
    pub(super) fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let target = self.drop_target.take();
        self.end_drag(cx);
        if let Some(target) = target.filter(|t| t.valid && t.import) {
            self.drop_external(paths.paths(), &target.folder, cx)
        }
    }
    /// How row `path` answers the drag: the folder fill, the insertion line
    /// beside it, or neither; and whether it is being dragged.
    pub(super) fn drop_feedback(&self, path: &Path, cx: &App) -> (bool, bool, bool) {
        if !cx.has_active_drag() {
            return (false, false, false);
        }
        let dragged = self.dragging.iter().any(|p| p == path);
        match &self.drop_target {
            Some(t) if t.valid && t.row.as_deref() == Some(path) => (!t.beside, t.beside, dragged),
            _ => (false, false, dragged),
        }
    }
    /// `.tree-row.drop-parent-target::before`: a 2px focus-ring line under
    /// the row, from its content at `indent`.
    pub(super) fn insertion_line(indent: f32, t: Theme) -> impl IntoElement {
        div()
            .absolute()
            .left(px(metric::SIDEBAR_ROW_CONTENT_LEFT + indent + 2.))
            .right(px(10.))
            .bottom(px(2.))
            .h(px(2.))
            .rounded_full()
            .bg(t.focus_ring)
            .shadow(vec![BoxShadow {
                color: theme::alpha(t.focus_ring, 0.16).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
    }
    /// `.explorer-tree-drop-feedback`: files from outside over the tree show
    /// a dashed outline with where they go, tinted when the project's root
    /// takes them.
    pub(super) fn import_overlay(&self, t: Theme, cx: &App) -> Option<AnyElement> {
        let target = self
            .drop_target
            .as_ref()
            .filter(|t| t.valid && t.import && cx.has_active_drag())?;
        Some(
            div()
                .absolute()
                .inset(px(4.))
                .flex()
                .items_end()
                .justify_center()
                .p(px(12.))
                .border_1()
                .border_dashed()
                .border_color(t.focus_ring)
                .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                .when(target.row.is_none(), |d| d.bg(theme::alpha(t.accent, 0.05)))
                .child(
                    div()
                        .debug_selector(|| "explorer-drop-hint".into())
                        .min_w_0()
                        .px(px(10.))
                        .py(px(6.))
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(metric::SIDEBAR_ROW_RADIUS))
                        .bg(t.sidebar)
                        .text_color(t.accent_text)
                        .text_size(px(theme::ty().ui.control))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(18.))
                        .text_center()
                        .child(tr("shared-ui.explorer.dropToAddFiles")),
                )
                .into_any_element(),
        )
    }
    /// While a drag is on, the first mouse-up anywhere ends it here too
    /// (after the drop it may be, so the drop still sees its target).
    pub(super) fn drag_end_watch(&self) -> Option<impl IntoElement> {
        if self.drop_target.is_none() && self.dragging.is_empty() {
            return None;
        }
        let view = self.weak.clone();
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let view = view.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let view = view.clone();
                            cx.defer(move |cx| {
                                let _ = view.update(cx, |s, cx| s.end_drag(cx));
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    /// `getDropIntent` and `isValidMoveTarget`.
    #[test]
    fn a_folder_takes_the_drop_above_its_lower_third_and_nothing_moves_into_itself() {
        let folder = Path::new("docs/guides");
        assert_eq!(drop_intent(folder, true, 0.2), (folder.into(), false));
        assert_eq!(drop_intent(folder, true, 0.7), ("docs".into(), true));
        assert_eq!(
            drop_intent(Path::new("docs/a.md"), false, 0.1),
            ("docs".into(), true)
        );
        assert_eq!(
            drop_intent(Path::new("a.md"), false, 0.5),
            ("".into(), true)
        );
        let paths = [PathBuf::from("docs/a.md"), PathBuf::from("notes")];
        assert!(can_move(&paths, Path::new("docs/guides")));
        assert!(!can_move(&paths, Path::new("docs")), "already there");
        assert!(!can_move(&paths, Path::new("notes/inner")), "into itself");
        assert!(!can_move(&paths, Path::new("notes")));
        assert!(!can_move(&[], Path::new("docs")));
    }
}
