//! GPUI wrapper elements for single-handle document selection:
//! [`DocumentSelectionHost`] (viewport registration + one-pass projection) and
//! `RowAnchor` (visual scroll anchor tracking across virtualized rows).
use super::boundary::{capture_boundary, to_layout_space};
use super::geometry::project_run_range;
use super::selection::DocumentSelection;
use gpui::{prelude::*, *};
use gpui_kit::base::TextSelectionRegistration;
use std::rc::Rc;

/// Element wrapper that records a visible row's top coordinate for scroll anchoring.
pub(super) struct RowAnchor {
    selection: DocumentSelection,
    row_index: usize,
    child: Option<AnyElement>,
}

impl RowAnchor {
    pub(super) fn new(selection: DocumentSelection, row_index: usize, child: AnyElement) -> Self {
        Self {
            selection,
            row_index,
            child: Some(child),
        }
    }
}

impl IntoElement for RowAnchor {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RowAnchor {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self
            .child
            .as_mut()
            .expect("RowAnchor child")
            .request_layout(window, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.selection
            .frame
            .borrow_mut()
            .begin_row(self.row_index, bounds.origin.y);
        self.child
            .as_mut()
            .expect("RowAnchor child")
            .prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child
            .as_mut()
            .expect("RowAnchor child")
            .paint(window, cx);
    }
}

/// Transparent viewport wrapper registering the single `TextSelectionHandle`.
pub struct DocumentSelectionHost {
    id: ElementId,
    selection: DocumentSelection,
    scroll_y: Rc<dyn Fn() -> Pixels>,
    on_bounds: Option<Rc<dyn Fn(Bounds<Pixels>)>>,
    child: Option<AnyElement>,
}

impl DocumentSelectionHost {
    pub(super) fn new(
        id: impl Into<ElementId>,
        selection: DocumentSelection,
        scroll_y: Rc<dyn Fn() -> Pixels>,
        child: AnyElement,
    ) -> Self {
        Self {
            id: id.into(),
            selection,
            scroll_y,
            on_bounds: None,
            child: Some(child),
        }
    }

    /// Invoked in `prepaint` with the host's resolved viewport bounds immediately
    /// before prepainting the child list (without mutating any GPUI entity).
    pub fn on_bounds(mut self, callback: impl Fn(Bounds<Pixels>) + 'static) -> Self {
        self.on_bounds = Some(Rc::new(callback));
        self
    }
}

impl IntoElement for DocumentSelectionHost {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for DocumentSelectionHost {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self
            .child
            .as_mut()
            .expect("DocumentSelectionHost child")
            .request_layout(window, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(on_bounds) = &self.on_bounds {
            on_bounds(bounds);
        }
        self.selection.frame.borrow_mut().begin_frame();
        // Clip the participant hitbox to the viewport so drag auto-scroll
        // measures against the visible scrollable bounds.
        let hitbox = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        });
        self.child
            .as_mut()
            .expect("DocumentSelectionHost child")
            .prepaint(window, cx);

        let raw_scroll_y = (self.scroll_y)();
        let is_active = self.selection.handle.snapshot(cx).is_some();
        let row_count = self.selection.configured_row_count();
        let (scroll_offset, has_text, hit_runs) = {
            let mut frame = self.selection.frame.borrow_mut();
            frame.finish_prepaint(bounds, raw_scroll_y, is_active, row_count);
            (
                point(px(0.), frame.visual_scroll_y),
                !frame.text_bounds.is_empty(),
                frame.hit_runs.clone(),
            )
        };
        // Accept drags starting from margins/gutters anywhere inside the
        // viewport (like an editor or browser), while keeping exact per-run
        // bounds for multi-click hit testing and blank-click focus checks.
        let text_bounds = if has_text { vec![bounds] } else { Vec::new() };
        self.selection.handle.set_hit_test_runs(&hit_runs, cx);
        let registration = TextSelectionRegistration::new(hitbox, bounds)
            .with_scroll_offset(scroll_offset)
            .with_text_bounds(text_bounds)
            .with_rendered_element(&self.selection.handle, window, cx);
        self.selection.handle.register(registration, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let snapshot = self.selection.handle.snapshot(cx);
        let select_all = self.selection.select_all.get();
        let has_selected_text = {
            let mut frame = self.selection.frame.borrow_mut();
            frame.projected.clear();
            if select_all {
                let projected = frame
                    .runs
                    .iter()
                    .map(|run| ((run.row_index, run.local_index), 0..run.text.len()))
                    .collect();
                frame.projected = projected;
                self.selection.row_count.get() > 0 || !frame.runs.is_empty()
            } else if let Some(snapshot) = snapshot.as_ref()
                && let Some(projected) = frame.reflow_ranges(snapshot.anchor(), snapshot.cursor())
            {
                frame.projected = projected;
                true
            } else if let Some(snapshot) = snapshot
                && let Some(points) = snapshot.window_points()
            {
                frame.reflowed = false;
                let mut projected = std::collections::HashMap::new();
                for run in &frame.runs {
                    if let Some(range) = project_run_range(
                        &run.text,
                        &run.layout,
                        to_layout_space(points.anchor(), run.visual_offset_y),
                        to_layout_space(points.cursor(), run.visual_offset_y),
                    ) {
                        projected.insert((run.row_index, run.local_index), range);
                    }
                }
                let any_visible = !projected.is_empty();
                if any_visible {
                    if frame
                        .anchor_boundary
                        .as_ref()
                        .is_none_or(|b| b.endpoint != Some(snapshot.anchor()))
                        && let Some(boundary) =
                            capture_boundary(&frame.runs, snapshot.anchor(), points.anchor())
                    {
                        frame.anchor_boundary = Some(boundary);
                    }
                    if frame
                        .cursor_boundary
                        .as_ref()
                        .is_none_or(|b| b.endpoint != Some(snapshot.cursor()))
                        && let Some(boundary) =
                            capture_boundary(&frame.runs, snapshot.cursor(), points.cursor())
                    {
                        frame.cursor_boundary = Some(boundary);
                    }
                }
                frame.projected = projected;
                any_visible || frame.anchor_boundary.is_some() || frame.cursor_boundary.is_some()
            } else {
                frame.clear_boundaries();
                false
            }
        };
        let was_selected = self.selection.had_selection.replace(has_selected_text);
        if has_selected_text && !was_selected && !self.selection.focus.is_focused(window) {
            let focus = self.selection.focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        self.child
            .as_mut()
            .expect("DocumentSelectionHost child")
            .paint(window, cx);
    }
}
