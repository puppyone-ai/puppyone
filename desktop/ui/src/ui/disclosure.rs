//! Product-wide single-tree GPUI disclosure animation primitive (`220ms`
//! symmetric jerk-limited trapezoid curve from [`crate::ui::motion`]).
//!
//! # Architecture (GPUI / Taffy Best Practice)
//!
//! Never detach a collapsible subtree with `layout_as_root(Definite(w), MinContent)`:
//! detached roots drop their parent's `align-items: stretch`, causing `v_flex()`
//! cards and `flex_1()` tracks (such as timeline swimlanes) to shrink-wrap to
//! `0px` while animating and snap wide only after settling.
//!
//! Instead, [`disclosure_reveal`] keeps `child` inside the **same Taffy layout
//! tree**:
//! - **Settled open (`!frame.animating`)**: normal-flow `width: 100%; height: auto`
//!   stretch column, recording exact height into `height_slot` on every `prepaint`.
//! - **Animating (`frame.animating`)**: outer clip container (`position: relative;
//!   width: 100%; height: measured * openness; overflow: hidden`) wraps an inner
//!   measurement container (`position: absolute; top: 0; left: 0; width: 100%;
//!   height: auto; flex-direction: column; align-items: stretch`). Taffy lays out
//!   `child` at **100% exact final width** and full natural height on every single
//!   frame (`0%..100%`), while `window.with_content_mask` clips the reveal cleanly
//!   top-to-bottom on open and bottom-to-top on close.
use super::motion::{DISCLOSURE_DURATION, Timeline, disclosure_progress};
use gpui::{prelude::*, *};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
struct DisclosureTransition {
    row_id: String,
    from: f32,
    to: f32,
    timeline: Timeline,
}

impl DisclosureTransition {
    fn openness(&self) -> f32 {
        let eased = disclosure_progress(self.timeline.time());
        (self.from + (self.to - self.from) * eased).clamp(0., 1.)
    }

    fn finished(&self) -> bool {
        self.timeline.finished()
    }
}

/// One collapsible surface's painted disclosure state for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisclosureFrame {
    /// `0.0` (closed) through `1.0` (open), eased along the trapezoid curve.
    pub openness: f32,
    /// Whether this surface is actively transitioning on this frame.
    pub animating: bool,
    /// Logically closed, yet still painting an inert retracting curtain.
    pub closing_ghost: bool,
}

impl DisclosureFrame {
    pub const fn settled(open: bool) -> Self {
        Self {
            openness: if open { 1. } else { 0. },
            animating: false,
            closing_ghost: false,
        }
    }

    /// Whether the collapsible body should remain mounted on this frame.
    pub fn visible(self, open: bool) -> bool {
        open || self.closing_ghost
    }
}

/// Shared natural-height measurement slot written by [`DisclosureReveal::prepaint`]
/// and read on subsequent animation frames without manual width prop drilling.
pub type MeasuredHeight = Rc<Cell<f32>>;

/// Tracks active disclosure transitions and measured natural heights across
/// collapsible surfaces (e.g. transcript timelines, folded tool groups, step
/// details, sidebar groups).
#[derive(Default)]
pub struct DisclosureTracker {
    transitions: HashMap<String, DisclosureTransition>,
    heights: HashMap<String, MeasuredHeight>,
    /// Live-row sub-items (e.g. dynamically appearing timeline lanes) already
    /// observed per expanded container so newly appearing items glide in smoothly.
    seen_live_items: HashMap<String, HashSet<u8>>,
}

impl DisclosureTracker {
    /// Starts or smoothly reverses a disclosure transition for `key` on `row_id`.
    /// When `animate` is `false` (`prefers-reduced-motion`), snaps directly.
    pub fn set_target(
        &mut self,
        key: impl Into<String>,
        row_id: impl Into<String>,
        open: bool,
        animate: bool,
    ) {
        self.set_target_with(key, row_id, open, animate, Timeline::start);
    }

    fn set_target_with(
        &mut self,
        key: impl Into<String>,
        row_id: impl Into<String>,
        open: bool,
        animate: bool,
        make_timeline: impl FnOnce(Duration) -> Timeline,
    ) {
        let key = key.into();
        if !animate {
            self.transitions.remove(&key);
            return;
        }
        let current = self
            .transitions
            .get(&key)
            .map(DisclosureTransition::openness)
            .unwrap_or(if open { 0. } else { 1. });
        let target = if open { 1. } else { 0. };
        let span = (target - current).abs();
        if span < 0.001 {
            self.transitions.remove(&key);
            return;
        }
        let duration = DISCLOSURE_DURATION.mul_f32(span.clamp(0.05, 1.));
        self.transitions.insert(
            key,
            DisclosureTransition {
                row_id: row_id.into(),
                from: current,
                to: target,
                timeline: make_timeline(duration),
            },
        );
    }

    /// Returns the persistent natural-height slot for `key`.
    pub fn height_slot(&mut self, key: &str) -> MeasuredHeight {
        if let Some(slot) = self.heights.get(key) {
            slot.clone()
        } else {
            let slot = Rc::new(Cell::new(0.));
            self.heights.insert(key.to_owned(), slot.clone());
            slot
        }
    }

    /// Observes dynamically appearing sub-items (such as live timeline lanes)
    /// under `owner_id`: first call hydrates quietly; subsequent new tags start
    /// a smooth reveal transition under `key_prefix:{owner_id}:{tag}`.
    pub fn observe_live_items(
        &mut self,
        owner_id: &str,
        key_prefix: &str,
        tags: &[u8],
        animate: bool,
    ) -> bool {
        let Some(seen) = self.seen_live_items.get_mut(owner_id) else {
            self.seen_live_items
                .insert(owner_id.to_owned(), tags.iter().copied().collect());
            return false;
        };
        let mut new_tags = Vec::new();
        for &tag in tags {
            if seen.insert(tag) {
                new_tags.push(tag);
            }
        }
        let mut started = false;
        if animate {
            for tag in new_tags {
                let key = format!("{key_prefix}:{owner_id}:{tag}");
                self.set_target(key, owner_id, true, true);
                started = true;
            }
        }
        started
    }

    /// Clears observed live sub-item state when `owner_id` collapses.
    pub fn reset_live_items(&mut self, owner_id: &str, key_prefix: &str) {
        self.seen_live_items.remove(owner_id);
        let prefix = format!("{key_prefix}:{owner_id}:");
        self.transitions.retain(|k, _| !k.starts_with(&prefix));
        self.heights.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Current frame state for `key` whose logical open state is `open`.
    pub fn frame(&self, key: &str, open: bool) -> DisclosureFrame {
        if let Some(tr) = self.transitions.get(key) {
            let openness = tr.openness();
            DisclosureFrame {
                openness,
                animating: true,
                closing_ghost: !open && openness > 0.001,
            }
        } else {
            DisclosureFrame::settled(open)
        }
    }

    /// Advances active transitions, pruning finished ones and returning the
    /// deduplicated `row_id`s that need layout re-measurement this frame
    /// (including rows whose transition just settled so their final height
    /// commits cleanly).
    pub fn tick(&mut self) -> Vec<String> {
        if self.transitions.is_empty() {
            return Vec::new();
        }
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for tr in self.transitions.values() {
            if seen.insert(tr.row_id.as_str()) {
                rows.push(tr.row_id.clone());
            }
        }
        self.transitions.retain(|_, tr| !tr.finished());
        rows
    }

    /// Whether at least one disclosure transition is still running.
    pub fn has_active(&self) -> bool {
        !self.transitions.is_empty()
    }

    /// Clears all running transitions and cached heights (e.g. conversation switch).
    pub fn clear(&mut self) {
        self.transitions.clear();
        self.heights.clear();
        self.seen_live_items.clear();
    }

    /// Tests: advance an active transition's controlled clock explicitly.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_controlled_target(
        &mut self,
        key: impl Into<String>,
        row_id: impl Into<String>,
        open: bool,
    ) {
        self.set_target_with(key, row_id, open, true, Timeline::controlled);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_all(&mut self, by: Duration) {
        for tr in self.transitions.values_mut() {
            tr.timeline.advance(by);
        }
    }
}

/// Wraps a collapsible body in a single-tree Taffy reveal container so `child`
/// always lays out at **100% parent width** on every frame (`0%..100%`) while
/// revealing top-to-bottom on open and retracting bottom-to-top on close.
pub fn disclosure_reveal(
    child: AnyElement,
    frame: DisclosureFrame,
    height_slot: MeasuredHeight,
) -> AnyElement {
    DisclosureReveal {
        child,
        frame,
        height_slot,
    }
    .into_any_element()
}

struct DisclosureReveal {
    child: AnyElement,
    frame: DisclosureFrame,
    height_slot: MeasuredHeight,
}

struct DisclosureLayoutState {
    /// `Some(inner_id)` while animating (absolute full-width measure box);
    /// `None` when settled in normal flow.
    inner_layout_id: Option<LayoutId>,
}

impl IntoElement for DisclosureReveal {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for DisclosureReveal {
    type RequestLayoutState = DisclosureLayoutState;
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
        let child_layout_id = self.child.request_layout(window, cx);
        if !self.frame.animating {
            let style = Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: Some(AlignItems::Stretch),
                size: size(
                    Length::Definite(DefiniteLength::Fraction(1.)),
                    Length::Auto,
                ),
                min_size: size(px(0.).into(), Length::Auto),
                ..Default::default()
            };
            let layout_id = window.request_layout(style, [child_layout_id], cx);
            return (
                layout_id,
                DisclosureLayoutState {
                    inner_layout_id: None,
                },
            );
        }

        // Single-tree full-width absolute wrapper: preserves `align-items: stretch`
        // across 100% of the parent width while allowing `child` to lay out at
        // its full natural height independent of the outer animated clip height.
        let inner_style = Style {
            position: Position::Absolute,
            inset: Edges {
                top: px(0.).into(),
                left: px(0.).into(),
                right: Length::Auto,
                bottom: Length::Auto,
            },
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            size: size(
                Length::Definite(DefiniteLength::Fraction(1.)),
                Length::Auto,
            ),
            min_size: size(px(0.).into(), Length::Auto),
            ..Default::default()
        };
        let inner_layout_id = window.request_layout(inner_style, [child_layout_id], cx);

        let natural_h = self.height_slot.get();
        let visible_h = (natural_h * self.frame.openness.clamp(0., 1.)).max(0.);
        let outer_style = Style {
            position: Position::Relative,
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            size: size(
                Length::Definite(DefiniteLength::Fraction(1.)),
                px(visible_h).into(),
            ),
            min_size: size(px(0.).into(), Length::Auto),
            overflow: Point::new(Overflow::Hidden, Overflow::Hidden),
            ..Default::default()
        };
        let outer_layout_id = window.request_layout(outer_style, [inner_layout_id], cx);
        (
            outer_layout_id,
            DisclosureLayoutState {
                inner_layout_id: Some(inner_layout_id),
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(inner_id) = state.inner_layout_id {
            let inner_bounds = window.layout_bounds(inner_id);
            let measured = f32::from(inner_bounds.size.height);
            if measured > 0. {
                self.height_slot.set(measured);
            }
            let mask_bounds = bounds.intersect(&window.content_mask().bounds);
            window.with_content_mask(Some(ContentMask { bounds: mask_bounds }), |window| {
                self.child.prepaint(window, cx);
            });
        } else {
            let settled_h = f32::from(bounds.size.height);
            if settled_h > 0. {
                self.height_slot.set(settled_h);
            }
            self.child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if state.inner_layout_id.is_some() {
            let mask_bounds = bounds.intersect(&window.content_mask().bounds);
            window.with_content_mask(Some(ContentMask { bounds: mask_bounds }), |window| {
                self.child.paint(window, cx);
            });
        } else {
            self.child.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn opens_closes_and_reverses_mid_flight_along_sidebar_trapezoid() {
        let mut tracker = DisclosureTracker::default();
        assert!(!tracker.has_active());
        assert_eq!(
            tracker.frame("step:1", false),
            DisclosureFrame::settled(false)
        );

        tracker.set_controlled_target("step:1", "row:1", true);
        assert!(tracker.has_active());
        let start = tracker.frame("step:1", true);
        assert!(start.animating);
        assert!(!start.closing_ghost);
        assert!(start.openness < 0.001);

        tracker.advance_all(DISCLOSURE_DURATION / 2);
        let mid = tracker.frame("step:1", true);
        assert!((mid.openness - 0.5).abs() < 0.001);

        // Mid-flight reversal continues smoothly from 0.5 -> 0.
        tracker.set_controlled_target("step:1", "row:1", false);
        let reversed = tracker.frame("step:1", false);
        assert!(reversed.animating);
        assert!(reversed.closing_ghost);
        assert!(reversed.visible(false));
        assert!((reversed.openness - 0.5).abs() < 0.001);

        tracker.advance_all(DISCLOSURE_DURATION / 2);
        let affected = tracker.tick();
        assert_eq!(affected, vec!["row:1".to_owned()]);
        assert!(!tracker.has_active());
        assert_eq!(
            tracker.frame("step:1", false),
            DisclosureFrame::settled(false)
        );
    }

    #[test]
    fn reduced_motion_snaps_without_transition() {
        let mut tracker = DisclosureTracker::default();
        tracker.set_target_with("step:1", "row:1", true, false, Timeline::controlled);
        assert!(!tracker.has_active());
        assert_eq!(tracker.frame("step:1", true), DisclosureFrame::settled(true));
    }

    #[test]
    fn live_items_hydrate_quietly_and_animate_new_entries() {
        let mut tracker = DisclosureTracker::default();
        assert!(!tracker.observe_live_items("row:live", "live-lane", &[0], true));
        assert!(!tracker.has_active());
        assert!(tracker.observe_live_items("row:live", "live-lane", &[0, 2], true));
        assert!(tracker.has_active());
        let frame = tracker.frame("live-lane:row:live:2", true);
        assert!(frame.animating);
        assert!(frame.openness < 0.05);
    }
}
