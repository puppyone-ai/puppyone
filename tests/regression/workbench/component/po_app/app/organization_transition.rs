//! The old workspace on its way out, in a window that shows one plain colour
//! per workspace.
use super::*;
use core::prelude::v1::test;
use gpui::{TestAppContext, VisualTestContext};

const OLD: u32 = 0xaa0000;
const NEW: u32 = 0x0000aa;

struct Page {
    color: u32,
    reveal: Entity<Reveal>,
}
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(gpui::rgb(self.color))
            .child(self.reveal.clone())
    }
}

fn page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    let (page, cx) = cx.add_window_view(|_, cx| Page {
        color: OLD,
        reveal: cx.new(Reveal::new),
    });
    cx.simulate_resize(size(px(1180.), px(760.)));
    (page, cx)
}

fn switch(page: &Entity<Page>, color: u32, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| {
        page.color = color;
        global_machines(cx).update(cx, |_, cx| cx.emit(OrganizationSwitched));
        cx.notify();
    });
    cx.run_until_parked();
}

/// Frames pass until the light is `t` of its way; 1 is until it is gone.
fn frames(page: &Entity<Page>, t: f32, cx: &mut VisualTestContext) {
    for _ in 0..100 {
        let time = page.read_with(cx, |page, cx| {
            let leaving = page.reveal.read(cx).leaving.as_ref();
            leaving.map(|leaving| leaving.motion.time())
        });
        if time.is_none_or(|time| time >= t) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    panic!("the light never got to {t}");
}

/// How much of `color` is painted at a point of the window, the parts of one
/// quad together.
fn painted(color: u32, x: f32, y: f32, cx: &mut VisualTestContext) -> f32 {
    cx.update(|window, _| {
        let at = point(px(x), px(y)).scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.content_mask.bounds.contains(&at) && quad.bounds.contains(&at))
            .filter_map(|quad| {
                let painted = quad.background.as_solid()?;
                let same = Hsla::from(gpui::rgb(color));
                (painted.a > 0. && Hsla { a: 1., ..painted } == same).then_some(painted.a)
            })
            .fold(0., f32::max)
    })
}

#[gpui::test]
fn the_new_workspace_shows_where_the_light_has_been(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    switch(&page, NEW, cx);
    // The first frame looks like the last one of the old workspace, but the
    // new one is already there under it.
    for y in [10., 380., 750.] {
        assert_eq!(painted(OLD, 118., y, cx), 1.);
        assert_eq!(painted(NEW, 118., y, cx), 1.);
    }
    frames(&page, 0.3, cx);
    assert_eq!(painted(OLD, 118., 10., cx), 1.);
    assert_eq!(painted(OLD, 118., 750., cx), 0.);
    // The change is soft: some of it is on its way.
    let partly = (0..760).filter(|y| {
        let left = painted(OLD, 118., *y as f32 + 0.5, cx);
        (0.01..0.99).contains(&left)
    });
    let partly = partly.count();
    assert!((50..=75).contains(&partly), "{partly}");
    frames(&page, 1., cx);
    assert_eq!(painted(OLD, 118., 10., cx), 0.);
    page.read_with(cx, |page, cx| assert!(page.reveal.read(cx).leaving.is_none()));
    // Nothing keeps the window busy afterwards.
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui::test]
fn a_second_switch_goes_on_from_what_is_on_screen(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    switch(&page, NEW, cx);
    frames(&page, 0.3, cx);
    switch(&page, 0x00aa00, cx);
    // Half old, half new, over the third.
    assert_eq!(painted(OLD, 118., 10., cx), 1.);
    assert_eq!(painted(OLD, 118., 750., cx), 0.);
    assert_eq!(painted(NEW, 118., 750., cx), 1.);
    frames(&page, 1., cx);
    assert_eq!(painted(OLD, 118., 10., cx), 0.);
    assert_eq!(painted(NEW, 118., 750., cx), 0.);
}

#[gpui::test]
fn a_resized_window_lets_the_old_workspace_go(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    switch(&page, NEW, cx);
    cx.simulate_resize(size(px(900.), px(600.)));
    assert_eq!(painted(OLD, 118., 10., cx), 0.);
}

#[gpui::test]
fn stays_still_when_asked_to_or_when_nobody_saw_it(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    let reveal = page.read_with(cx, |page, _| page.reveal.clone());
    // The window was covered while the workspace changed.
    let switched = cx.executor().now();
    cx.executor().advance_clock(STALE);
    reveal.update(cx, |reveal, cx| {
        reveal.switched = Some(switched);
        cx.notify();
    });
    cx.run_until_parked();
    reveal.read_with(cx, |reveal, _| {
        assert!(reveal.switched.is_none() && reveal.leaving.is_none())
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    switch(&page, NEW, cx);
    assert_eq!(painted(OLD, 118., 10., cx), 0.);
}

/// A picture the new workspace no longer needs may still be part of the old
/// frame; its place in the atlas must not go to another one.
#[gpui::test]
fn pictures_of_the_old_workspace_stay_until_it_is_gone(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    switch(&page, NEW, cx);
    let picture = render_image_from_bgra(1, 1, vec![0; 4], 0).unwrap();
    cx.update(|window, _| window.drop_image(picture).unwrap());
    assert_eq!(cx.update(|window, _| window.waiting_image_drops()), 1);
    frames(&page, 1., cx);
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(cx.update(|window, _| window.waiting_image_drops()), 0);
}
