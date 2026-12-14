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

fn renders_in_one_second(top: f32, count: usize, mixed: bool, cx: &mut TestAppContext) -> usize {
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
