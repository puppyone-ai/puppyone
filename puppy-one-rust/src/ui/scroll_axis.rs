//! Strict axis-locked horizontal scroll primitives shared by File Preview
//! (`file_bench`) and Agent Chat (`chat_session`).
//!
//! Why this exists instead of GPUI's bare `.overflow_x_scroll()`:
//! - GPUI's default `.overflow_x_scroll()` (without `restrict_scroll_to_axis`)
//!   maps vertical `delta.y` onto `scroll_offset.x`, causing wide code blocks,
//!   tables, and math blocks to slide sideways whenever the user scrolls the
//!   outer document vertically.
//! - Even with per-element `restrict_scroll_to_axis`, starting a vertical swipe
//!   outside a wide block and sliding into it mid-gesture/mid-momentum lets
//!   micro horizontal trackpad noise nudge the block sideways.
//!
//! Architecture:
//! 1. Outer vertical scroll hosts (`EditorView`, `TranscriptView`) own one
//!    [`ScrollGestureLatch`] and observe wheel events in `DispatchPhase::Capture`
//!    via plain `Cell` slots (zero entity writes, preserving `gpui-fast` scroll
//!    compositing).
//! 2. Nested horizontal viewports render clipped content via `.overflow_hidden()`
//!    plus explicit [`HorizontalScrollState`] (`left(-offset_x)`) and register
//!    [`horizontal_wheel_overlay`] in `DispatchPhase::Bubble`.
//! 3. Vertical gestures stay 100% with the outer document. Only clear horizontal
//!    swipes (`|dx| > |dy| * 1.25`) or `Shift + Wheel` pan horizontally, and
//!    consume the event (`overscroll-behavior-x: contain`).
use gpui::{prelude::*, *};
use gpui_kit::base::ScrollbarHandle;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

/// Minimum ratio of `|dx| / |dy|` required to classify an unlatched gesture as
/// horizontal inside a vertically scrolling document. Biasing above `1.0` keeps
/// casual diagonal vertical scrolls from accidentally bumping code blocks.
const HORIZONTAL_DOMINANCE_RATIO: f32 = 1.25;
/// Ratio + minimum pixel magnitude required for a user to deliberately pivot
/// mid-gesture from a latched vertical swipe to a horizontal swipe without
/// lifting fingers (matches GPUI `OngoingScroll` unlock feel).
const AXIS_UNLOCK_RATIO: f32 = 1.9;
const AXIS_UNLOCK_MIN_PX: f32 = 6.0;
/// Idle gap after which a latched trackpad gesture resets cleanly even if the
/// platform skipped `TouchPhase::Ended`.
const GESTURE_IDLE_TIMEOUT: Duration = Duration::from_millis(160);

/// Dominant axis of an active scroll gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollGestureAxis {
    Vertical,
    Horizontal,
}

/// Host-level scroll-axis session latch shared between a vertical scroll host
/// (observing in `DispatchPhase::Capture`) and all nested horizontal viewports
/// inside it (querying in `DispatchPhase::Bubble`).
///
/// Backed exclusively by `Cell`s so updating it during wheel events mutates
/// zero GPUI entities and never invalidates cached scroll layers.
#[derive(Clone, Default)]
pub struct ScrollGestureLatch {
    axis: Rc<Cell<Option<ScrollGestureAxis>>>,
    active_touch: Rc<Cell<bool>>,
    last_at: Rc<Cell<Option<Instant>>>,
    last_observed_delta: Rc<Cell<Option<(u32, u32, u8)>>>,
}

impl ScrollGestureLatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current latched axis (for diagnostics and tests).
    pub fn latched_axis(&self) -> Option<ScrollGestureAxis> {
        self.axis.get()
    }

    /// Observes a wheel event during `DispatchPhase::Capture` on the outer
    /// vertical scroll host so the gesture axis is already latched before any
    /// nested code block, table, or formula runs its bubble handler.
    pub fn observe(&self, event: &ScrollWheelEvent, line_height: Pixels) {
        self.observe_at(event, line_height, Instant::now());
    }

    pub fn observe_at(&self, event: &ScrollWheelEvent, line_height: Pixels, now: Instant) {
        let delta = event.delta.pixel_delta(line_height);
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        self.observe_raw(dx, dy, event.modifiers.shift, event.touch_phase, now);
    }

    /// Pure deterministic core of [`Self::observe_at`].
    pub fn observe_raw(
        &self,
        dx: f32,
        dy: f32,
        shift: bool,
        phase: TouchPhase,
        now: Instant,
    ) -> Option<ScrollGestureAxis> {
        let phase_tag = match phase {
            TouchPhase::Started => 1,
            TouchPhase::Moved => 2,
            TouchPhase::Ended => 3,
            TouchPhase::Cancelled => 4,
        };
        self.last_observed_delta
            .set(Some((dx.to_bits(), dy.to_bits(), phase_tag)));

        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.axis.set(None);
            self.active_touch.set(false);
            self.last_at.set(None);
            return None;
        }

        // Explicit `Shift + vertical wheel` always intends horizontal pan for
        // desktop mouse users without polluting a trackpad gesture latch.
        if shift && dx.abs() < 0.01 && dy.abs() > 0.0 {
            return Some(ScrollGestureAxis::Horizontal);
        }

        let timed_out = self
            .last_at
            .get()
            .is_none_or(|prev| now.saturating_duration_since(prev) >= GESTURE_IDLE_TIMEOUT);

        if phase == TouchPhase::Started {
            self.active_touch.set(true);
            self.axis.set(None);
            self.last_at.set(Some(now));
            if dx.abs() < 0.01 && dy.abs() < 0.01 {
                return None;
            }
            let axis = classify_single_event(dx, dy);
            self.axis.set(axis);
            return axis;
        }

        // `TouchPhase::Moved`:
        if timed_out {
            self.active_touch.set(false);
            self.axis.set(None);
        }

        let ax = dx.abs();
        let ay = dy.abs();
        if ax < 0.01 && ay < 0.01 {
            return self.axis.get();
        }

        if self.active_touch.get() {
            self.last_at.set(Some(now));
            match self.axis.get() {
                None => {
                    let axis = classify_single_event(dx, dy);
                    self.axis.set(axis);
                    axis
                }
                Some(ScrollGestureAxis::Vertical) => {
                    if ax >= AXIS_UNLOCK_MIN_PX && ax >= ay * AXIS_UNLOCK_RATIO {
                        self.axis.set(Some(ScrollGestureAxis::Horizontal));
                        Some(ScrollGestureAxis::Horizontal)
                    } else {
                        Some(ScrollGestureAxis::Vertical)
                    }
                }
                Some(ScrollGestureAxis::Horizontal) => {
                    if ay >= AXIS_UNLOCK_MIN_PX && ay >= ax * AXIS_UNLOCK_RATIO {
                        self.axis.set(Some(ScrollGestureAxis::Vertical));
                        Some(ScrollGestureAxis::Vertical)
                    } else {
                        Some(ScrollGestureAxis::Horizontal)
                    }
                }
            }
        } else {
            // Discrete wheel or synthetic `TouchPhase::Moved` without a prior
            // `Started`: classify each event strictly on its own axes without
            // cross-locking independent wheel ticks.
            classify_single_event(dx, dy)
        }
    }

    /// Returns the horizontal pixel delta to apply to a nested horizontal
    /// scrollport, or `None` when the wheel event belongs to vertical document
    /// scrolling.
    pub fn horizontal_delta(&self, event: &ScrollWheelEvent, line_height: Pixels) -> Option<f32> {
        self.horizontal_delta_at(event, line_height, Instant::now())
    }

    pub fn horizontal_delta_at(
        &self,
        event: &ScrollWheelEvent,
        line_height: Pixels,
        now: Instant,
    ) -> Option<f32> {
        let delta = event.delta.pixel_delta(line_height);
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        self.horizontal_delta_raw(dx, dy, event.modifiers.shift, event.touch_phase, now)
    }

    /// Pure deterministic core of [`Self::horizontal_delta_at`].
    pub fn horizontal_delta_raw(
        &self,
        dx: f32,
        dy: f32,
        shift: bool,
        phase: TouchPhase,
        now: Instant,
    ) -> Option<f32> {
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            return None;
        }
        if shift && dx.abs() < 0.01 && dy.abs() > 0.0 {
            return Some(dy);
        }

        // If an outer host already observed this exact gesture in Capture phase
        // (and it is an active trackpad gesture), honor the latched axis.
        let axis = if self.active_touch.get()
            && self
                .last_at
                .get()
                .is_some_and(|prev| now.saturating_duration_since(prev) < GESTURE_IDLE_TIMEOUT)
        {
            match self.axis.get() {
                Some(latched) => Some(latched),
                None => classify_single_event(dx, dy),
            }
        } else {
            classify_single_event(dx, dy)
        };

        match axis {
            Some(ScrollGestureAxis::Horizontal) if dx.abs() > 0.0 => Some(dx),
            _ => None,
        }
    }
}

fn classify_single_event(dx: f32, dy: f32) -> Option<ScrollGestureAxis> {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax < 0.01 && ay < 0.01 {
        return None;
    }
    if ax > ay * HORIZONTAL_DOMINANCE_RATIO {
        Some(ScrollGestureAxis::Horizontal)
    } else {
        Some(ScrollGestureAxis::Vertical)
    }
}

/// Transparent capture-phase observer element placed on a vertical scroll host
/// (`EditorView`, `TranscriptView`) so `latch.observe(...)` always runs before
/// any nested horizontal scrollport's bubble handler.
pub fn scroll_gesture_capture(latch: ScrollGestureLatch) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let latch = latch.clone();
            let line_height = window.line_height();
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, _, _| {
                if phase == DispatchPhase::Capture && bounds.contains(&event.position) {
                    latch.observe(event, line_height);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Persistent horizontal scroll state for an axis-locked inline viewport
/// (code block, formula, table, detail surface).
///
/// Backed by plain `Rc<Cell<_>>` slots and implements [`ScrollbarHandle`]
/// directly so [`crate::ui::scrollbar::horizontal`] drives it natively.
#[derive(Clone)]
pub struct HorizontalScrollState {
    offset_x: Rc<Cell<f32>>,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    content_width: Rc<Cell<f32>>,
}

impl Default for HorizontalScrollState {
    fn default() -> Self {
        Self::new()
    }
}

impl HorizontalScrollState {
    pub fn new() -> Self {
        Self {
            offset_x: Rc::new(Cell::new(0.)),
            viewport: Rc::new(Cell::new(Bounds::default())),
            content_width: Rc::new(Cell::new(0.)),
        }
    }

    /// Updates measured viewport bounds and intrinsic content width, clamping
    /// the stored offset if the pane widened.
    pub fn set_metrics(&self, viewport: Bounds<Pixels>, content_width: f32) {
        self.viewport.set(viewport);
        self.content_width.set(content_width.max(0.));
        let max = self.max_offset();
        let clamped = self.offset_x.get().clamp(0., max);
        self.offset_x.set(clamped);
    }

    /// Updates only the known content width (e.g. before prepaint bounds arrive).
    pub fn set_known_widths(&self, viewport_width: f32, content_width: f32) {
        let mut b = self.viewport.get();
        b.size.width = px(viewport_width.max(0.));
        self.viewport.set(b);
        self.content_width.set(content_width.max(0.));
        let max = self.max_offset();
        let clamped = self.offset_x.get().clamp(0., max);
        self.offset_x.set(clamped);
    }

    pub fn viewport_width(&self) -> f32 {
        f32::from(self.viewport.get().size.width).max(0.)
    }

    pub fn content_width(&self) -> f32 {
        self.content_width.get().max(self.viewport_width())
    }

    pub fn max_offset(&self) -> f32 {
        (self.content_width.get() - self.viewport_width()).max(0.)
    }

    pub fn overflows(&self) -> bool {
        self.max_offset() > 0.5
    }

    /// Current non-negative horizontal scroll offset (`0.0..=max_offset()`).
    pub fn offset_x(&self) -> f32 {
        self.offset_x.get().clamp(0., self.max_offset())
    }

    /// Sets the horizontal scroll offset, returning whether it moved.
    pub fn set_offset_x(&self, next: f32) -> bool {
        let clamped = next.clamp(0., self.max_offset());
        if (clamped - self.offset_x.get()).abs() < 0.01 {
            return false;
        }
        self.offset_x.set(clamped);
        true
    }

    /// Applies a platform horizontal wheel delta (`delta.x`, or `delta.y` from
    /// `Shift + Wheel`), returning whether the offset moved.
    pub fn scroll_by_wheel(&self, delta_x: f32) -> bool {
        self.set_offset_x(self.offset_x() - delta_x)
    }

    pub fn reset(&self) {
        self.offset_x.set(0.);
    }
}

impl ScrollbarHandle for HorizontalScrollState {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.viewport.get()
    }

    fn offset(&self) -> Point<Pixels> {
        point(px(-self.offset_x()), px(0.))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_offset_x(-f32::from(offset.x));
    }

    fn content_size(&self) -> Size<Pixels> {
        let b = self.viewport.get();
        size(px(self.content_width()), b.size.height)
    }
}

/// Installs an axis-locked bubble-phase horizontal wheel handler over a
/// viewport. Vertical gestures pass straight through to the outer document;
/// horizontal swipes and `Shift + Wheel` pan `state` and stop propagation
/// (`overscroll-behavior-x: contain`).
pub fn horizontal_wheel_overlay(
    state: HorizontalScrollState,
    latch: ScrollGestureLatch,
    on_scroll: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_scroll = Rc::new(on_scroll);
    canvas(
        {
            let state = state.clone();
            move |bounds, _, _| {
                let cw = state.content_width.get();
                state.set_metrics(bounds, cw);
            }
        },
        move |bounds, _, window, _| {
            let state = state.clone();
            let latch = latch.clone();
            let on_scroll = on_scroll.clone();
            let line_height = window.line_height();
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || !bounds.contains(&event.position)
                    || !state.overflows()
                {
                    return;
                }
                let Some(dx) = latch.horizontal_delta(event, line_height) else {
                    return;
                };
                // `overscroll-behavior-x: contain`: intentional horizontal pan
                // never leaks into vertical document scrolling, even at edges.
                cx.stop_propagation();
                if state.scroll_by_wheel(dx) {
                    on_scroll(window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Measures an inner child's intrinsic width during prepaint and feeds it into
/// `state`, allowing dynamic horizontal viewports (like Chat code blocks) to
/// detect overflow without guessing glyph widths upfront.
pub fn content_width_probe(state: HorizontalScrollState) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            let vp = state.viewport.get();
            state.set_metrics(vp, f32::from(bounds.size.width));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Quiet bottom-edge overlay horizontal scrollbar mounted only when `state`
/// overflows horizontally.
pub fn horizontal_scrollbar_overlay(
    id: impl Into<ElementId>,
    state: HorizontalScrollState,
) -> Option<AnyElement> {
    if !state.overflows() {
        return None;
    }
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(10.))
            .child(crate::ui::scrollbar::horizontal(id, &state))
            .into_any_element(),
    )
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn vertical_and_sloppy_diagonal_scrolls_never_trigger_horizontal_pan() {
        let latch = ScrollGestureLatch::new();
        let t0 = Instant::now();

        // Pure vertical wheel (both Started and Moved).
        latch.observe_raw(0., -36., false, TouchPhase::Started, t0);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
        assert_eq!(
            latch.horizontal_delta_raw(0., -36., false, TouchPhase::Started, t0),
            None
        );

        // Sloppy macOS trackpad vertical swipe carrying accidental 4px horizontal drift.
        let t1 = t0 + Duration::from_millis(16);
        latch.observe_raw(4., -28., false, TouchPhase::Moved, t1);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
        assert_eq!(
            latch.horizontal_delta_raw(4., -28., false, TouchPhase::Moved, t1),
            None
        );

        // Tail of vertical momentum entering a wide code block with tiny dx > dy (< 6px):
        // must STAY vertically locked and NEVER drift the code block sideways!
        let t2 = t1 + Duration::from_millis(16);
        latch.observe_raw(2.5, -1.0, false, TouchPhase::Moved, t2);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
        assert_eq!(
            latch.horizontal_delta_raw(2.5, -1.0, false, TouchPhase::Moved, t2),
            None
        );

        // TouchPhase::Ended releases the latch cleanly.
        let t3 = t2 + Duration::from_millis(16);
        latch.observe_raw(0., 0., false, TouchPhase::Ended, t3);
        assert_eq!(latch.latched_axis(), None);
    }

    #[test]
    fn intentional_horizontal_pan_and_shift_wheel_scroll_horizontally() {
        let latch = ScrollGestureLatch::new();
        let t0 = Instant::now();

        // Intentional horizontal trackpad swipe (`|dx| > |dy| * 1.25`).
        latch.observe_raw(-24., -4., false, TouchPhase::Started, t0);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Horizontal));
        assert_eq!(
            latch.horizontal_delta_raw(-24., -4., false, TouchPhase::Started, t0),
            Some(-24.)
        );

        // Minor vertical finger wobble mid-horizontal-swipe stays horizontal.
        let t1 = t0 + Duration::from_millis(16);
        latch.observe_raw(-8., 3., false, TouchPhase::Moved, t1);
        assert_eq!(
            latch.horizontal_delta_raw(-8., 3., false, TouchPhase::Moved, t1),
            Some(-8.)
        );

        // Shift + vertical mouse wheel always pans horizontally even right after vertical scroll.
        let t2 = t1 + Duration::from_millis(16);
        latch.observe_raw(0., 0., false, TouchPhase::Ended, t2);
        latch.observe_raw(0., -30., false, TouchPhase::Started, t2);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
        assert_eq!(
            latch.horizontal_delta_raw(0., -30., true, TouchPhase::Moved, t2),
            Some(-30.)
        );
    }

    #[test]
    fn deliberate_mid_gesture_pivot_unlocks_horizontal_axis() {
        let latch = ScrollGestureLatch::new();
        let t0 = Instant::now();

        latch.observe_raw(0., -20., false, TouchPhase::Started, t0);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));

        // Strong deliberate horizontal swipe (>= 6px and >= 1.9x vertical) unlocks.
        let t1 = t0 + Duration::from_millis(20);
        latch.observe_raw(-16., -2., false, TouchPhase::Moved, t1);
        assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Horizontal));
        assert_eq!(
            latch.horizontal_delta_raw(-16., -2., false, TouchPhase::Moved, t1),
            Some(-16.)
        );
    }

    #[test]
    fn horizontal_scroll_state_clamps_on_wheel_and_viewport_widening() {
        let state = HorizontalScrollState::new();
        state.set_known_widths(300., 700.);
        assert!(state.overflows());
        assert_eq!(state.max_offset(), 400.);
        assert!(state.scroll_by_wheel(-120.));
        assert_eq!(state.offset_x(), 120.);
        assert!(state.scroll_by_wheel(-999.));
        assert_eq!(state.offset_x(), 400.);
        assert!(!state.scroll_by_wheel(-50.));

        // Widening the pane clamps offset_x cleanly.
        state.set_known_widths(600., 700.);
        assert_eq!(state.max_offset(), 100.);
        assert_eq!(state.offset_x(), 100.);

        // Once content fits completely, overflows becomes false and offset resets to 0.
        state.set_known_widths(800., 700.);
        assert!(!state.overflows());
        assert_eq!(state.offset_x(), 0.);
    }
}
