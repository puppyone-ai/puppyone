//! Exercise the actual rich-text row, both before and after its KaTeX snapshot.
use super::super::{RenderActions, math, render_impl};
use super::{Answer, FIBONACCI};
use crate::features::chat_session::ui::theme::AgentTheme;
use crate::render_service::{Rendered, seed_ready_for_tests};
use crate::ui::appearance::ActiveAppearance as _;
use core::prelude::v1::test;
use gpui::{prelude::*, *};
use std::sync::Arc;

fn ready(cx: &mut VisualTestContext, tex: &str, display: bool, width: f32, height: f32) {
    cx.update(|w, cx| {
        let theme = AgentTheme::new(&cx.palette());
        let request = math::request(
            tex,
            display,
            crate::theme::ty().left.content,
            crate::theme::alpha(theme.text, 0.94),
            theme.canvas,
        );
        let frame = image::Frame::new(image::RgbaImage::new(width as u32, height as u32));
        seed_ready_for_tests(
            &request,
            Rendered {
                image: Arc::new(RenderImage::new(vec![frame])),
                width,
                height,
                baseline: height * 0.75,
            },
        );
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn snapshots_replace_fallback_in_a_cached_answer_without_overlapping_prose(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Answer(FIBONACCI));
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let first = "agent-math-image:root.2:0";
    let second = "agent-math-image:root.2:1";
    assert!(cx.debug_bounds(first).is_none());
    // A late first result must not prevent the second from rendering.
    ready(cx, "F(1)=1", false, 55., 18.);
    assert!(cx.debug_bounds(first).is_none());
    assert!(cx.debug_bounds(second).is_some());
    ready(cx, "F(0)=0", false, 55., 18.);
    ready(cx, "F(n)=F(n-1)+F(n-2)", true, 210., 30.);
    let first = cx.debug_bounds(first).unwrap();
    let second = cx.debug_bounds(second).unwrap();
    let block = cx.debug_bounds("agent-math-image:root.1:0").unwrap();
    let row = cx.debug_bounds("agent-math-inline").unwrap();
    assert_eq!(first.size, size(px(55.), px(18.)));
    assert_eq!(first.top(), second.top());
    assert!(first.left() >= row.left() + px(25.), "no overlap with 其中");
    assert!(
        first.right() + px(8.) <= second.left(),
        "punctuation between atoms"
    );
    assert!(second.right() + px(8.) <= row.right());
    assert!(block.bottom() <= row.top());
    assert!(
        (block.center().x - row.center().x).abs() <= px(1.),
        "{block:?} vs {row:?}"
    );
}

#[gpui::test]
fn a_tall_fraction_and_a_wide_display_fit_a_narrow_reply(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Answer("前文 $\\frac{a}{b}$。\n$$a+b+c$$\n后文"));
    ready(cx, r"\frac{a}{b}", false, 26., 54.);
    ready(cx, "a+b+c", true, 640., 80.);
    let inline = cx.debug_bounds("agent-math-inline").unwrap();
    let fraction = cx.debug_bounds("agent-math-image:root.0:math:0:0").unwrap();
    let display = cx.debug_bounds("agent-math-image:root.0:math:1:0").unwrap();
    assert!(fraction.top() >= inline.top() && fraction.bottom() <= inline.bottom());
    assert!(display.top() > fraction.bottom());
    assert!(display.left() >= px(0.) && display.right() <= px(240.));
    // GPUI snaps each edge to a device pixel, not to a multiple of 8px.
    assert!(display.size.width > px(200.));
    let expected_height = cx.update(|w, _| w.pixel_snap(display.size.width / 8.));
    assert_eq!(display.size.height, expected_height, "{display:?}");
}

struct Streaming(&'static str);
impl Render for Streaming {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_impl(
            None,
            self.0,
            cx.palette(),
            "live",
            0,
            0,
            360.,
            true,
            None,
            None,
            None,
            0,
            RenderActions::default(),
            w,
            cx,
        )
    }
}

#[gpui::test]
fn streaming_promotes_only_complete_equations_and_retires_replaced_images(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, _| Streaming("$$x^2$"));
    ready(cx, "x^2", true, 48., 24.);
    let display = "agent-math-image:root.0:0";
    for (message, expected) in [
        ("$$x^2$", false),
        ("$$x^2$$", true),
        (r"\[x^2\]", true),
        ("$$x^2$$\n\n继续 $x", true),
        ("$$y^2$$", false),
        ("`$$x^2$$`", false),
        ("```math\nx^2\n", false),
        ("```math\nx^2\n```", true),
        ("```rust\n$$x^2$$\n```", false),
    ] {
        view.update(cx, |v, cx| {
            v.0 = message;
            cx.notify();
        });
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(cx.debug_bounds(display).is_some(), expected, "{message:?}");
    }
}
