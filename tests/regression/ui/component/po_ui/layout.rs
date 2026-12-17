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
