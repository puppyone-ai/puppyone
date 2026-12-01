//! Single-handle virtualized document text-selection coordinator.
use super::boundary::{CapturedBoundary, PaintedRun, RowTextProvider, copy_selected_text};
use super::host::{DocumentSelectionHost, RowAnchor};
use gpui::{prelude::*, *};
use gpui_kit::base::{TextSelection, TextSelectionEvent, TextSelectionHandle, TextSelectionRun};
use std::{
    cell::{Cell, RefCell},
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

#[derive(Default)]
pub(super) struct SelectionFrame {
    /// Visible glyph-bearing bounds (clipped to active content masks).
    pub(super) text_bounds: Vec<Bounds<Pixels>>,
    /// Visible laid-out text runs in reading order.
    pub(super) runs: Vec<PaintedRun>,
    /// Runs supplied to `WindowSelectionState` for double/triple-click hit testing.
    pub(super) hit_runs: Vec<TextSelectionRun>,
    /// Pre-projected UTF-8 byte ranges paired with `runs` for this frame's paint.
    pub(super) projected: Vec<Option<Range<usize>>>,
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
        self.text_bounds.clear();
        self.runs.clear();
        self.hit_runs.clear();
        self.projected.clear();
    }

    pub(super) fn record_row_top(&mut self, row_index: usize, y: Pixels) {
        if self
            .curr_row_tops
            .last()
            .is_some_and(|(last, _)| *last == row_index)
        {
            return;
        }
        self.curr_row_tops.push((row_index, y));
    }

    pub(super) fn update_scroll(
        &mut self,
        origin: Point<Pixels>,
        raw_scroll_y: Pixels,
        is_active: bool,
    ) {
        if let Some(last_origin) = self.last_origin {
            // Find any row visible in both frames to measure exact visual scroll delta
            // independent of unmeasured rows above gaining heights.
            let visual_delta = self.curr_row_tops.iter().find_map(|(ix, curr_y)| {
                self.prev_row_tops
                    .iter()
                    .find(|(prev_ix, _)| prev_ix == ix)
                    .map(|(_, prev_y)| (*curr_y - origin.y) - (*prev_y - last_origin.y))
            });
            if let Some(delta) = visual_delta {
                self.visual_scroll_y += delta;
            } else if is_active {
                self.visual_scroll_y += raw_scroll_y - self.last_raw_scroll_y;
            } else {
                self.visual_scroll_y = raw_scroll_y;
            }
        } else {
            self.visual_scroll_y = raw_scroll_y;
        }
        self.last_origin = Some(origin);
        self.last_raw_scroll_y = raw_scroll_y;
    }

    pub(super) fn clear_boundaries(&mut self) {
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
                    copy_selected_text(
                        &handle_for_copy,
                        &frame.borrow(),
                        select_all.get(),
                        row_count.get(),
                        row_text.borrow().as_ref(),
                        cx,
                    )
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
    pub fn host(
        &self,
        id: impl Into<ElementId>,
        raw_scroll_y: Pixels,
        child: AnyElement,
    ) -> DocumentSelectionHost {
        DocumentSelectionHost::new(id, self.clone(), raw_scroll_y, child)
    }

    /// Wraps a document row so its visual top coordinate anchors scroll tracking.
    pub fn wrap_row(&self, row_index: usize, child: AnyElement) -> AnyElement {
        RowAnchor::new(self.clone(), row_index, child).into_any_element()
    }

    pub(super) fn push_run(
        &self,
        row_index: usize,
        text: SharedString,
        layout: TextLayout,
        visible_bounds: Bounds<Pixels>,
        join_before: &'static str,
    ) -> usize {
        let mut frame = self.frame.borrow_mut();
        let run_index = frame.runs.len();
        frame.runs.push(PaintedRun {
            row_index,
            text: text.clone(),
            layout: layout.clone(),
            join_before,
        });
        if visible_bounds.size.width > px(0.) && visible_bounds.size.height > px(0.) {
            frame.text_bounds.push(visible_bounds);
            frame.hit_runs.push(
                TextSelectionRun::new(text, layout, visible_bounds)
                    .with_document_order(run_index as u64),
            );
        }
        run_index
    }

    pub(super) fn projected_range(&self, run_index: usize) -> Option<Range<usize>> {
        self.frame
            .borrow()
            .projected
            .get(run_index)
            .and_then(|range| range.clone())
    }
}
