//! Motion that repeats while something is going on: a running dot, a
//! turning ring, a breathing border.
//!
//! GPUI's `with_animation(.., Animation::new(..).repeat(), ..)` redraws the
//! view that holds it on every display frame (120 a second on ProMotion) for
//! as long as the element is laid out, scrolled out of sight or not, and each
//! element keeps its own schedule. A view with a few running Agents then
//! redraws as fast as the display can show it, all the time. A [`Loop`]
//! instead asks the shared redraw clock ([`super::redraw`]) for exactly the
//! redraws its motion shows:
//! - at the pace the motion needs ([`Loop::turn`] and [`Loop::travel`] 60 a
//!   second, [`Loop::breathe`] 30, [`Loop::steps`] once per step);
//! - only while it is painted inside its window's visible area;
//! - all loops of a window redraw together;
//! - and never when the person asked for reduced motion: it rests at the
//!   start of its cycle.
use super::redraw::redraw_at;
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window, px,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

/// How often a looping motion needs a new picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    /// Every `Duration` (positions and turns 60 a second, colour 30).
    Every(Duration),
    /// At each of `n` even steps of the cycle (a blink, a stepping grid).
    Steps(u32),
}

/// One repeating motion: its cycle, its pace and its easing.
#[derive(Clone)]
pub struct Loop {
    period: Duration,
    pace: Pace,
    easing: Rc<dyn Fn(f32) -> f32>,
}

impl Loop {
    fn new(period: Duration, pace: Pace) -> Self {
        Self {
            period: period.max(Duration::from_millis(1)),
            pace,
            easing: Rc::new(|t| t),
        }
    }

    /// Something turning (a spinner ring): 60 pictures a second.
    pub fn turn(period: Duration) -> Self {
        Self::new(period, Pace::Every(Duration::from_micros(16_667)))
    }

    /// Something moving (a hop, a sliding mark): 60 pictures a second.
    pub fn travel(period: Duration) -> Self {
        Self::new(period, Pace::Every(Duration::from_micros(16_667)))
    }

    /// Opacity or colour easing in and out: 30 pictures a second is smooth
    /// for a change spread over a second or more.
    pub fn breathe(period: Duration) -> Self {
        Self::new(period, Pace::Every(Duration::from_micros(33_333)))
    }

    /// A motion that jumps between `steps` states per cycle (a blink is 2):
    /// one picture per step, exactly when it changes.
    pub fn steps(period: Duration, steps: u32) -> Self {
        Self::new(period, Pace::Steps(steps.max(1)))
    }

    pub fn with_easing(mut self, easing: impl Fn(f32) -> f32 + 'static) -> Self {
        self.easing = Rc::new(easing);
        self
    }

    /// How far through its cycle the loop is `elapsed` after it started.
    fn phase(&self, elapsed: Duration) -> f32 {
        let period = self.period.as_nanos();
        (elapsed.as_nanos() % period) as f32 / period as f32
    }

    /// When the picture next changes after `elapsed`, as time from now.
    fn next_change(&self, elapsed: Duration) -> Duration {
        match self.pace {
            Pace::Every(frame) => frame,
            Pace::Steps(steps) => {
                let step = self.period.as_nanos() / steps as u128;
                let into = elapsed.as_nanos() % step.max(1);
                Duration::from_nanos((step - into).max(1) as u64)
            }
        }
    }
}

/// Repeats [`Loop`] motion on an element.
pub trait LoopExt: IntoElement + Sized + 'static {
    /// `animator` gets the element and how far through its cycle the loop
    /// is (eased, `0..1`).
    fn looping(
        self,
        id: impl Into<ElementId>,
        motion: Loop,
        animator: impl Fn(Self, f32) -> Self + 'static,
    ) -> Looping<Self> {
        Looping {
            id: id.into(),
            element: Some(self),
            motion,
            animator: Box::new(animator),
            running: false,
        }
    }
}

impl<E: IntoElement + 'static> LoopExt for E {}

pub struct Looping<E> {
    id: ElementId,
    element: Option<E>,
    motion: Loop,
    animator: Box<dyn Fn(E, f32) -> E>,
    /// Set at layout: whether this frame shows a moving picture.
    running: bool,
}

impl<E: IntoElement + 'static> IntoElement for Looping<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// When the loop first showed (a loop starts where it appears, as a CSS
/// animation does).
struct Started(Instant);

impl<E: IntoElement + 'static> Element for Looping<E> {
    type RequestLayoutState = (AnyElement, Duration);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let now = cx.background_executor().now();
        let elapsed = window.with_element_state(id.unwrap(), |started, _| {
            let started = started.unwrap_or(Started(now));
            (now.saturating_duration_since(started.0), started)
        });
        let frozen = super::frozen_time();
        self.running = frozen.is_none() && !cx.reduce_motion();
        let phase = match frozen {
            Some(at) => at,
            None if self.running => self.motion.phase(elapsed),
            None => 0.,
        };
        let element = self.element.take().expect("laid out once");
        let mut element = (self.animator)(element, (self.motion.easing)(phase)).into_any_element();
        (element.request_layout(window, cx), (element, elapsed))
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (element, elapsed): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.running && visible(bounds, window) {
            let when = cx.background_executor().now() + self.motion.next_change(*elapsed);
            redraw_at(when, window, cx);
        }
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        (element, _): &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}

/// Some of `bounds` shows inside the window's visible area.
pub fn visible(bounds: Bounds<Pixels>, window: &Window) -> bool {
    let shown = bounds.intersect(&window.content_mask().bounds);
    shown.size.width > px(0.) && shown.size.height > px(0.)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_step_loop_redraws_exactly_when_its_step_changes() {
        let blink = Loop::steps(Duration::from_millis(1000), 2);
        assert_eq!(
            blink.next_change(Duration::ZERO),
            Duration::from_millis(500)
        );
        assert_eq!(
            blink.next_change(Duration::from_millis(1200)),
            Duration::from_millis(300)
        );
        assert_eq!(blink.phase(Duration::from_millis(1250)), 0.25);
    }

    #[test]
    fn smooth_loops_redraw_at_their_pace() {
        let ring = Loop::turn(Duration::from_millis(900));
        let pulse = Loop::breathe(Duration::from_millis(2000));
        assert!(ring.next_change(Duration::ZERO) < Duration::from_millis(17));
        assert!(pulse.next_change(Duration::ZERO) > Duration::from_millis(33));
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use crate::ui::motion::redraw;
    use core::prelude::v1::test;
    use gpui::{
        Context, InteractiveElement, ParentElement, Render, StatefulInteractiveElement, Styled,
        TestAppContext, div, size,
    };

    /// Counts its renders; shows `count` breathing dots (each at its own
    /// pace when `mixed`), at `top` px down a 100 px tall scroller.
    struct Dot {
        renders: usize,
        top: f32,
        count: usize,
        mixed: bool,
    }

    impl Render for Dot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            div().size_full().child(
                div().id("scroller").h(px(100.)).overflow_y_scroll().child(
                    div()
                        .h(px(self.top + 10.))
                        .relative()
                        .children((0..self.count).map(|i| {
                            let motion = if self.mixed && i % 2 == 1 {
                                Loop::steps(Duration::from_millis(1100), 2)
                            } else {
                                Loop::breathe(Duration::from_millis(1500 + 100 * i as u64))
                            };
                            div()
                                .absolute()
                                .top(px(self.top))
                                .left(px(8. * i as f32))
                                .size(px(6.))
                                .looping(("dot", i), motion, |d, t| d.opacity(t))
                        })),
                ),
            )
        }
    }

    fn renders_in_one_second(
        top: f32,
        count: usize,
        mixed: bool,
        cx: &mut TestAppContext,
    ) -> usize {
        let (view, cx) = cx.add_window_view(|_, _| Dot {
            renders: 0,
            top,
            count,
            mixed,
        });
        cx.simulate_resize(size(px(200.), px(200.)));
        cx.run_until_parked();
        let before = view.read_with(cx, |v, _| v.renders);
        for _ in 0..100 {
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
        }
        view.read_with(cx, |v, _| v.renders) - before
    }

    #[gpui::test]
    fn a_visible_loop_redraws_at_its_pace_not_the_displays(cx: &mut TestAppContext) {
        let renders = renders_in_one_second(10., 1, false, cx);
        // `breathe`: 30 a second (the test clock moves in 10 ms steps).
        assert!((20..=40).contains(&renders), "{renders} renders");
    }

    /// Ten loops at different paces in one view redraw it together, about as
    /// often as one does, not ten times as often.
    #[gpui::test]
    fn loops_in_one_view_share_its_redraws(cx: &mut TestAppContext) {
        let renders = renders_in_one_second(10., 10, true, cx);
        assert!((20..=45).contains(&renders), "{renders} renders");
    }

    #[gpui::test]
    fn a_loop_scrolled_out_of_sight_never_redraws(cx: &mut TestAppContext) {
        assert_eq!(renders_in_one_second(400., 3, true, cx), 0);
        assert_eq!(cx.update(redraw::waiting), 0);
    }
}
