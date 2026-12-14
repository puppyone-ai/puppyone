//! Single-handle virtualized document text-selection coordinator.
use super::boundary::{CapturedBoundary, PaintedRun, RowTextProvider, copy_selected_text};
use super::host::{DocumentSelectionHost, RowAnchor};
use super::objects::RunText;
use gpui::{prelude::*, *};
use gpui_kit::base::{TextSelection, TextSelectionEvent, TextSelectionHandle, TextSelectionRun};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

/// Shared text-selection coordinator owned by one scrollable/virtualized view.
#[derive(Clone)]
pub struct DocumentSelection {
    pub(super) handle: TextSelectionHandle,
    pub(super) focus: FocusHandle,
    pub(super) frame: Rc<RefCell<SelectionFrame>>,
    pub(super) select_all: Rc<Cell<bool>>,
    row_text: Rc<RefCell<Option<RowTextProvider>>>,
    pub(super) row_count: Rc<Cell<usize>>,
    pub(super) had_selection: Rc<Cell<bool>>,
}

struct CachedRunEntry {
    text: RunText,
    layout: TextLayout,
    /// Unclipped vertical bounds (horizontally clipped to inner scroll masks)
    /// in current window coordinates.
    raw_bounds: Bounds<Pixels>,
    join_before: &'static str,
}

struct CachedRowRuns {
    row_top: Pixels,
    visual_offset_y: Pixels,
    runs: Vec<CachedRunEntry>,
}

#[derive(Default)]
pub(super) struct SelectionFrame {
    /// A template reflow changes pixel positions while the selected document stays the same.
    pub(super) reflowed: bool,
    /// Visible glyph-bearing bounds (clipped to active content masks).
    pub(super) text_bounds: Vec<Bounds<Pixels>>,
    /// Visible laid-out text runs in reading order (including held composited rows).
    pub(super) runs: Vec<PaintedRun>,
    /// Runs supplied to `WindowSelectionState` for double/triple-click hit testing.
    pub(super) hit_runs: Vec<TextSelectionRun>,
    /// Pre-projected UTF-8 byte ranges keyed by `(row_index, local_index)` for this frame's paint.
    pub(super) projected: HashMap<(usize, usize), Range<usize>>,
    /// Per-row retained runs so `gpui-fast` composited scroll frames keep accurate
    /// hit-test & selection geometry for rows whose prepaint was skipped.
    cached_rows: BTreeMap<usize, CachedRowRuns>,
    /// Row indices freshly prepainted during the current frame.
    touched_rows: HashSet<usize>,
    /// `(row_index, window_top_y)` recorded on the previous and current frames.
    prev_row_tops: Vec<(usize, Pixels)>,
    curr_row_tops: Vec<(usize, Pixels)>,
    /// Monotonic visual scroll offset so unmeasured-row height changes never jump
    /// an active selection anchor when scrolling upward.
    pub(super) visual_scroll_y: Pixels,
    /// Last container origin and raw list scroll offset for fallback tracking.
    last_origin: Option<Point<Pixels>>,
    last_raw_scroll_y: Pixels,
    /// Captured boundary text for the anchor row while it was visible on screen.
    pub(super) anchor_boundary: Option<CapturedBoundary>,
    /// Captured boundary text for the cursor row while it was visible on screen.
    pub(super) cursor_boundary: Option<CapturedBoundary>,
}

impl SelectionFrame {
    pub(super) fn begin_frame(&mut self) {
        self.prev_row_tops = std::mem::take(&mut self.curr_row_tops);
        self.touched_rows.clear();
        self.projected.clear();
    }

    pub(super) fn begin_row(&mut self, row_index: usize, y: Pixels) {
        if !self
            .curr_row_tops
            .last()
            .is_some_and(|(last, _)| *last == row_index)
        {
            self.curr_row_tops.push((row_index, y));
        }
        self.touched_rows.insert(row_index);
        self.cached_rows.insert(
            row_index,
            CachedRowRuns {
                row_top: y,
                visual_offset_y: px(0.),
                runs: Vec::new(),
            },
        );
    }

    pub(super) fn push_run_entry(
        &mut self,
        row_index: usize,
        text: RunText,
        layout: TextLayout,
        raw_bounds: Bounds<Pixels>,
        join_before: &'static str,
    ) -> (usize, usize) {
        if self.touched_rows.insert(row_index) {
            self.cached_rows.insert(
                row_index,
                CachedRowRuns {
                    row_top: raw_bounds.origin.y,
                    visual_offset_y: px(0.),
                    runs: Vec::new(),
                },
            );
        }
        let row = self
            .cached_rows
            .entry(row_index)
            .or_insert_with(|| CachedRowRuns {
                row_top: raw_bounds.origin.y,
                visual_offset_y: px(0.),
                runs: Vec::new(),
            });
        let local_index = row.runs.len();
        row.runs.push(CachedRunEntry {
            text,
            layout,
            raw_bounds,
            join_before,
        });
        (row_index, local_index)
    }

    pub(super) fn finish_prepaint(
        &mut self,
        viewport: Bounds<Pixels>,
        raw_scroll_y: Pixels,
        is_active: bool,
        row_count: Option<usize>,
    ) {
        let (visual_delta, delta_y) = if let Some(last_origin) = self.last_origin {
            // Find any row freshly measured in both frames to capture exact visual
            // scroll delta independent of unmeasured rows above gaining heights.
            let measured = self.curr_row_tops.iter().find_map(|(ix, curr_y)| {
                self.prev_row_tops
                    .iter()
                    .find(|(prev_ix, _)| prev_ix == ix)
                    .map(|(_, prev_y)| (*curr_y - viewport.origin.y) - (*prev_y - last_origin.y))
            });
            let origin_delta = viewport.origin.y - last_origin.y;
            if let Some(vis) = measured {
                (Some(vis), origin_delta + vis)
            } else {
                let raw_delta = raw_scroll_y - self.last_raw_scroll_y;
                (None, origin_delta + raw_delta)
            }
        } else {
            (None, px(0.))
        };
        if let Some(vis) = visual_delta {
            self.visual_scroll_y += vis;
        } else if self.last_origin.is_some() && is_active {
            self.visual_scroll_y += raw_scroll_y - self.last_raw_scroll_y;
        } else {
            self.visual_scroll_y = raw_scroll_y;
        }
        self.last_origin = Some(viewport.origin);
        self.last_raw_scroll_y = raw_scroll_y;

        let overscan = viewport.size.height.max(px(600.)) * 2.5;
        let keep_top = viewport.top() - overscan;
        let keep_bottom = viewport.bottom() + overscan;
        let touched = &self.touched_rows;
        self.cached_rows.retain(|&row_index, row| {
            if row_count.is_some_and(|count| row_index >= count) {
                return false;
            }
            if touched.contains(&row_index) {
                return true;
            }
            if delta_y != px(0.) {
                row.row_top += delta_y;
                row.visual_offset_y += delta_y;
                for entry in &mut row.runs {
                    entry.raw_bounds.origin.y += delta_y;
                }
            }
            if row.runs.is_empty() {
                row.row_top >= keep_top && row.row_top <= keep_bottom
            } else {
                row.runs
                    .iter()
                    .any(|e| e.raw_bounds.bottom() >= keep_top && e.raw_bounds.top() <= keep_bottom)
            }
        });

        self.runs.clear();
        self.text_bounds.clear();
        self.hit_runs.clear();
        for (&row_index, row) in &self.cached_rows {
            for (local_index, entry) in row.runs.iter().enumerate() {
                let visible = entry.raw_bounds.intersect(&viewport);
                let visible_non_empty = visible.size.width > px(0.) && visible.size.height > px(0.);
                let doc_order = self.runs.len() as u64;
                if visible_non_empty || row.visual_offset_y == px(0.) {
                    self.runs.push(PaintedRun {
                        row_index,
                        local_index,
                        text: entry.text.clone(),
                        layout: entry.layout.clone(),
                        join_before: entry.join_before,
                        visual_offset_y: row.visual_offset_y,
                    });
                }
                if visible_non_empty {
                    self.text_bounds.push(visible);
                    self.hit_runs.push(
                        TextSelectionRun::new(
                            entry.text.display.clone(),
                            entry.layout.clone(),
                            visible,
                        )
                        .with_document_order(doc_order)
                        .with_visual_offset(point(px(0.), row.visual_offset_y)),
                    );
                }
            }
        }
    }

    /// Re-project byte offsets within each row, independent of new wrapping and insets.
    /// Once an endpoint moves the normal pointer projection takes over again.
    pub(super) fn reflow_ranges(
        &self,
        anchor: gpui_kit::base::TextSelectionEndpoint,
        cursor: gpui_kit::base::TextSelectionEndpoint,
    ) -> Option<HashMap<(usize, usize), Range<usize>>> {
        if !self.reflowed {
            return None;
        }
        let a = self
            .anchor_boundary
            .as_ref()
            .filter(|a| a.endpoint == Some(anchor))?;
        let b = self
            .cursor_boundary
            .as_ref()
            .filter(|b| b.endpoint == Some(cursor))?;
        let (start, end) = if (a.row_index, a.prefix_end) <= (b.row_index, b.prefix_end) {
            (a, b)
        } else {
            (b, a)
        };
        let mut ranges = HashMap::new();
        let mut row = None;
        let mut offset = 0usize;
        for run in &self.runs {
            let ix = run.row_index;
            if ix < start.row_index || ix > end.row_index {
                continue;
            }
            if row != Some(ix) {
                offset = 0;
                row = Some(ix);
            }
            let source = run.text.source();
            if offset != 0 && !source.is_empty() {
                offset += run.join_before.len();
            }
            let lo = if ix == start.row_index {
                start.suffix_start.saturating_sub(offset)
            } else {
                0
            };
            let hi = if ix == end.row_index {
                end.prefix_end.saturating_sub(offset).min(source.len())
            } else {
                source.len()
            };
            if lo < hi && source.get(lo..hi).is_some() {
                ranges.insert(
                    (ix, run.local_index),
                    run.text.display_offset(lo)..run.text.display_offset(hi),
                );
            }
            offset += source.len();
        }
        Some(ranges)
    }

    pub(super) fn invalidate_cached_rows(&mut self) {
        self.reflowed = false;
        self.cached_rows.clear();
        self.touched_rows.clear();
        self.prev_row_tops.clear();
        self.curr_row_tops.clear();
    }

    pub(super) fn invalidate_cached_rows_from(&mut self, start_row: usize) {
        if self
            .anchor_boundary
            .as_ref()
            .is_some_and(|b| b.row_index >= start_row)
            || self
                .cursor_boundary
                .as_ref()
                .is_some_and(|b| b.row_index >= start_row)
        {
            self.reflowed = false;
        }
        self.cached_rows.retain(|&ix, _| ix < start_row);
    }

    pub(super) fn clear_boundaries(&mut self) {
        self.reflowed = false;
        self.anchor_boundary = None;
        self.cursor_boundary = None;
    }
}

impl DocumentSelection {
    /// Creates one shared selection coordinator bound to `view` and `focus`.
    pub fn new<V: 'static>(view: WeakEntity<V>, focus: FocusHandle, cx: &mut App) -> Self {
        let handle = TextSelectionHandle::new("", cx);
        let frame = Rc::new(RefCell::new(SelectionFrame::default()));
        let select_all = Rc::new(Cell::new(false));
        let row_text: Rc<RefCell<Option<RowTextProvider>>> = Rc::new(RefCell::new(None));
        let row_count = Rc::new(Cell::new(0usize));
        let had_selection = Rc::new(Cell::new(false));
        let view_id = view.entity_id();

        {
            let select_all = select_all.clone();
            let frame = frame.clone();
            let had_selection = had_selection.clone();
            handle
                .subscribe(
                    move |event, cx| match event {
                        TextSelectionEvent::SelectionChanged(snapshot) => {
                            if snapshot.is_some() {
                                select_all.set(false);
                            } else {
                                had_selection.set(false);
                                frame.borrow_mut().clear_boundaries();
                            }
                            cx.notify(view_id);
                        }
                        TextSelectionEvent::Cleared => {
                            select_all.set(false);
                            had_selection.set(false);
                            frame.borrow_mut().clear_boundaries();
                            cx.notify(view_id);
                        }
                        TextSelectionEvent::TouchSelectionChanged => {
                            cx.notify(view_id);
                        }
                        TextSelectionEvent::AutoScroll(_) => {}
                    },
                    cx,
                )
                .detach();
        }

        {
            let select_all = select_all.clone();
            let frame = frame.clone();
            let had_selection = had_selection.clone();
            handle.clear_with(
                move |cx| {
                    select_all.set(false);
                    had_selection.set(false);
                    frame.borrow_mut().clear_boundaries();
                    cx.notify(view_id);
                },
                cx,
            );
        }

        {
            let focus = focus.clone();
            let frame = frame.clone();
            handle.focus_with(
                move |window, cx| {
                    let pos = window.mouse_position();
                    let hit_text = frame
                        .borrow()
                        .text_bounds
                        .iter()
                        .any(|bounds| bounds.contains(&pos));
                    if hit_text {
                        focus.focus(window, cx);
                    }
                },
                cx,
            );
        }

        {
            let handle_for_copy = handle.clone();
            let frame = frame.clone();
            let select_all = select_all.clone();
            let row_text = row_text.clone();
            let row_count = row_count.clone();
            handle.copy_with(
                move |cx| {
                    super::strip_inline_spacers(&copy_selected_text(
                        &handle_for_copy,
                        &frame.borrow(),
                        select_all.get(),
                        row_count.get(),
                        row_text.borrow().as_ref(),
                        cx,
                    ))
                },
                cx,
            );
        }

        Self {
            handle,
            focus,
            frame,
            select_all,
            row_text,
            row_count,
            had_selection,
        }
    }

    /// Installs the plain-text lookup used for `SelectAll` and offscreen virtualized rows.
    pub fn set_row_source(
        &self,
        count: usize,
        provider: impl Fn(usize) -> Option<String> + 'static,
    ) {
        self.row_count.set(count);
        *self.row_text.borrow_mut() = Some(Rc::new(provider));
    }

    /// Discard stale glyph positions but retain the logical range for the same rows.
    pub fn prepare_reflow(&self) {
        let mut frame = self.frame.borrow_mut();
        frame.invalidate_cached_rows();
        frame.reflowed = frame.anchor_boundary.is_some() && frame.cursor_boundary.is_some();
    }

    /// Drops retained per-row selection geometry after a full list reset.
    pub fn invalidate_cached_rows(&self) {
        self.frame.borrow_mut().invalidate_cached_rows();
    }

    /// Drops retained per-row selection geometry from `start_row` onward after a splice.
    pub fn invalidate_cached_rows_from(&self, start_row: usize) {
        self.frame
            .borrow_mut()
            .invalidate_cached_rows_from(start_row);
    }

    pub(super) fn configured_row_count(&self) -> Option<usize> {
        self.row_text
            .borrow()
            .is_some()
            .then(|| self.row_count.get())
    }

    /// Selects every row in the document.
    pub fn select_all(&self, cx: &mut App) {
        self.select_all.set(true);
        self.handle.set_local_selection(true, cx);
    }

    /// Clears both window selection and local select-all.
    pub fn clear(&self, window: &mut Window, cx: &mut App) {
        self.select_all.set(false);
        self.had_selection.set(false);
        self.frame.borrow_mut().clear_boundaries();
        TextSelection::clear(window, cx);
    }

    /// Whether this document currently has a non-empty selection.
    pub fn has_selection(&self, cx: &App) -> bool {
        if self.select_all.get() {
            return self.row_count.get() > 0;
        }
        !self.selected_text(cx).is_empty()
    }

    /// Computes the currently selected text directly from the live selection snapshot.
    pub fn selected_text(&self, cx: &App) -> String {
        copy_selected_text(
            &self.handle,
            &self.frame.borrow(),
            self.select_all.get(),
            self.row_count.get(),
            self.row_text.borrow().as_ref(),
            cx,
        )
    }

    /// Wraps the scrollable viewport (`list`) so one participant coordinates all visible runs.
    /// `scroll_y` is queried lazily during `prepaint` (never `render`) to keep `gpui-fast`
    /// scroll-layer compositing intact.
    pub fn host(
        &self,
        id: impl Into<ElementId>,
        scroll_y: impl Fn() -> Pixels + 'static,
        child: AnyElement,
    ) -> DocumentSelectionHost {
        DocumentSelectionHost::new(id, self.clone(), Rc::new(scroll_y), child)
    }

    /// Wraps a document row so its visual top coordinate anchors scroll tracking.
    pub fn wrap_row(&self, row_index: usize, child: AnyElement) -> AnyElement {
        RowAnchor::new(self.clone(), row_index, child).into_any_element()
    }

    pub(super) fn push_run(
        &self,
        row_index: usize,
        text: RunText,
        layout: TextLayout,
        raw_bounds: Bounds<Pixels>,
        join_before: &'static str,
    ) -> (usize, usize) {
        self.frame
            .borrow_mut()
            .push_run_entry(row_index, text, layout, raw_bounds, join_before)
    }

    pub(super) fn projected_range(&self, key: (usize, usize)) -> Option<Range<usize>> {
        self.frame.borrow().projected.get(&key).cloned()
    }
}
