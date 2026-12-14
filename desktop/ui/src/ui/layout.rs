//! Responsive layout primitives for GPUI's one-way frame pipeline
//! (`render → request_layout → Taffy bounds → prepaint → paint`).
//!
//! Three-tier rule of thumb:
//! 1. **Declarative Flexbox first** (`w_full`, `max_w`, `mx_auto`, `flex_1`,
//!    `flex_grow` + `flex_basis(px(0.))`): zero frame lag, zero extra passes.
//! 2. **Same-frame [`with_bounds`]** when a subtree genuinely needs its exact
//!    resolved `Bounds<Pixels>` to choose structure, responsive breakpoints,
//!    pixel-exact sash placement, or pre-`prepaint` width for a child `list()`:
//!    builds, lays out, and prepaints the child inside the *same* frame's
//!    `prepaint` pass (matching GPUI's own `ViewElement::cached` pattern).
//! 3. **Deferred [`notify_after_draw`]** only when a post-layout measurement
//!    truly must update another ancestor/overlay on the next frame (e.g. a
//!    floating coachmark anchor or scroll-overflow gutter). Calling
//!    `cx.notify()` synchronously inside `DrawPhase::Prepaint` does not set
//!    GPUI's window dirty flag or wake the platform frame source; deferring
//!    runs once `draw_phase` returns to `DrawPhase::None`.
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, EntityId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Refineable as _, Size, Style,
    StyleRefinement, Styled, Window,
};

type BoundsBuilder = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> AnyElement>;

/// Single-frame bounds-aware layout container (GPUI equivalent of Flutter's
/// `LayoutBuilder`).
///
/// The container participates in its parent's Taffy layout using whatever
/// [`Styled`] rules are chained onto it (typically `.size_full()` or
/// `.w_full().h(...)`). Once Taffy resolves its exact current-frame
/// [`Bounds<Pixels>`], `build` runs in `prepaint`, lays out the returned child
/// synchronously via [`AnyElement::layout_as_root`], and prepaints it at
/// `bounds.origin` — zero frame lag and zero extra redraws.
pub fn with_bounds(
    id: impl Into<ElementId>,
    build: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> AnyElement + 'static,
) -> WithBounds {
    WithBounds {
        id: id.into(),
        style: StyleRefinement::default(),
        build: Some(Box::new(build)),
    }
}

/// Element returned by [`with_bounds`].
pub struct WithBounds {
    id: ElementId,
    style: StyleRefinement,
    build: Option<BoundsBuilder>,
}

impl Styled for WithBounds {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for WithBounds {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for WithBounds {
    type RequestLayoutState = Style;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        let layout_id = window.request_layout(style.clone(), [], cx);
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _style: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let build = self.build.take()?;
        let mut child = build(bounds, window, cx);
        child.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
        child.prepaint_at(bounds.origin, window, cx);
        Some(child)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        style: &mut Self::RequestLayoutState,
        child: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        style.paint(bounds, window, cx, |window, cx| {
            if let Some(child) = child.as_mut() {
                child.paint(window, cx);
            }
        });
    }
}

/// Schedules `cx.notify(entity)` after the current draw cycle finishes.
///
/// Use this instead of synchronous `cx.notify()` inside `canvas` prepaint
/// callbacks: while GPUI is in `DrawPhase::Prepaint`, `invalidate_view` records
/// the view in `dirty_views` without setting the window's `dirty` flag or
/// waking the platform frame loop, leaving the window stuck on stale geometry
/// until an unrelated event triggers a redraw. Deferring runs during
/// `flush_effects` right after `draw()` restores `DrawPhase::None`.
pub fn notify_after_draw(entity: EntityId, cx: &mut App) {
    cx.defer(move |cx| cx.notify(entity));
}

#[cfg(test)]
mod component_tests {
    use super::{notify_after_draw, with_bounds};
    use core::prelude::v1::test;
    use gpui::{prelude::*, *};
    use std::{cell::Cell, rc::Rc};

    struct BoundsProbe {
        measured: Rc<Cell<f32>>,
    }

    impl Render for BoundsProbe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let measured = self.measured.clone();
            div().size_full().child(
                with_bounds("probe-bounds", move |bounds, _, _| {
                    let w = f32::from(bounds.size.width);
                    measured.set(w);
                    div()
                        .debug_selector(|| "probe-inner".into())
                        .w(px((w - 48.).clamp(200., 680.)))
                        .h(px(40.))
                        .into_any_element()
                })
                .size_full(),
            )
        }
    }

    /// `with_bounds` resolves and lays out its child at the exact current-frame
    /// width on frame 0 and on every resize in a single draw (zero frame lag).
    #[gpui::test]
    fn with_bounds_tracks_resizes_in_the_same_frame(cx: &mut TestAppContext) {
        let measured = Rc::new(Cell::new(0f32));
        let probe_measured = measured.clone();
        let (_view, cx) = cx.add_window_view(|_, _| BoundsProbe {
            measured: probe_measured,
        });

        for target in [600f32, 480., 900., 420.] {
            cx.update(|window, cx| {
                window.resize(size(px(target), px(500.)));
                window.bounds_changed(cx);
                window.draw(cx).clear(cx);
            });
            assert_eq!(measured.get(), target);
            let inner = cx.debug_bounds("probe-inner").expect("inner painted");
            let expected = (target - 48.).clamp(200., 680.);
            assert!(
                (f32::from(inner.size.width) - expected).abs() < 0.5,
                "at viewport {target}, inner width {} should match {expected} in the same frame",
                f32::from(inner.size.width)
            );
        }
    }

    struct DeferredProbe {
        seen_width: f32,
        draws: usize,
    }

    impl Render for DeferredProbe {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.draws += 1;
            let entity = cx.entity();
            let shown = self.seen_width;
            div()
                .size_full()
                .child(
                    div()
                        .debug_selector(|| "deferred-box".into())
                        .w(px(shown))
                        .h(px(20.)),
                )
                .child(
                    canvas(
                        move |bounds, _, cx| {
                            let width = f32::from(bounds.size.width);
                            entity.update(cx, |s, cx| {
                                if (s.seen_width - width).abs() > 0.5 {
                                    s.seen_width = width;
                                    notify_after_draw(cx.entity_id(), cx);
                                }
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
        }
    }

    /// `notify_after_draw` inside a `canvas` prepaint schedules a real follow-up
    /// redraw instead of getting swallowed by `DrawPhase::Prepaint`.
    #[gpui::test]
    fn notify_after_draw_settles_measured_state_after_prepaint(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| DeferredProbe {
            seen_width: 0.,
            draws: 0,
        });
        cx.update(|window, cx| {
            window.resize(size(px(640.), px(400.)));
            window.bounds_changed(cx);
            window.draw(cx).clear(cx);
        });
        // Flush deferred effects settled the window automatically in test mode.
        let inner = cx.debug_bounds("deferred-box").expect("box painted");
        assert!(
            (f32::from(inner.size.width) - 640.).abs() < 0.5,
            "deferred notify settled box width to 640, got {}",
            f32::from(inner.size.width)
        );
        assert!(view.read_with(cx, |s, _| s.draws) >= 2);
    }
}
