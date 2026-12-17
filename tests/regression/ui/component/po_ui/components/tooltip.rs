use super::*;
use core::prelude::v1::test;
use gpui_kit::test::TestQueryExt as _;

struct TooltipBench {
    long_text: SharedString,
    short_label: SharedString,
    long_label: SharedString,
}

impl Render for TooltipBench {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let long_text = self.long_text.clone();
        let short_label = self.short_label.clone();
        let long_label = self.long_label.clone();
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("btn-a")
                    .debug_selector(|| "btn-a".into())
                    .absolute()
                    .left(px(100.))
                    .top(px(40.))
                    .w(px(32.))
                    .h(px(28.))
                    .tooltip(tooltip_with_shortcut("Show Agent", "⌘J")),
            )
            .child(
                div()
                    .id("btn-b")
                    .debug_selector(|| "btn-b".into())
                    .absolute()
                    .left(px(140.))
                    .top(px(40.))
                    .w(px(32.))
                    .h(px(28.))
                    .tooltip(tooltip("Source Control")),
            )
            .child(
                div()
                    .id("btn-bottom")
                    .debug_selector(|| "btn-bottom".into())
                    .absolute()
                    .left(px(100.))
                    .bottom(px(8.))
                    .w(px(32.))
                    .h(px(28.))
                    .tooltip(tooltip("Near bottom edge")),
            )
            .child(
                div()
                    .id("btn-long")
                    .debug_selector(|| "btn-long".into())
                    .absolute()
                    .left(px(200.))
                    .top(px(40.))
                    .w(px(32.))
                    .h(px(28.))
                    .tooltip(tooltip(long_text)),
            )
            .child(
                div()
                    .id("overflow-short")
                    .debug_selector(|| "overflow-short".into())
                    .absolute()
                    .left(px(100.))
                    .top(px(120.))
                    .w(px(80.))
                    .h(px(24.))
                    .maybe_tooltip(overflow_tooltip(short_label, 12., 76.)),
            )
            .child(
                div()
                    .id("overflow-long")
                    .debug_selector(|| "overflow-long".into())
                    .absolute()
                    .left(px(200.))
                    .top(px(120.))
                    .w(px(80.))
                    .h(px(24.))
                    .maybe_tooltip(overflow_tooltip(long_label, 12., 76.)),
            )
    }
}

fn setup(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| TooltipBench {
            long_text: "https://qubits-try.puppyone.ai/projects/very-long-workspace-identifier/documents/architecture/design-specification-v2.md".into(),
            short_label: "a.rs".into(),
            long_label: "extremely_long_filename_that_definitely_overflows_a_narrow_tile.markdown".into(),
        });
    cx.update(|w, cx| {
        w.activate_window();
        cx.set_reduce_motion(true);
    });
    cx.run_until_parked();
    draw(cx);
    cx
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

fn rest(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    draw(cx);
}

fn tooltip_labels(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
        w.find_all_by_role(Role::Tooltip)
            .iter()
            .map(|el| el.label().unwrap_or_default().to_owned())
            .collect()
    })
}

#[gpui::test]
fn hover_tooltip_anchors_centered_below_and_flips_above_bottom_edge(cx: &mut TestAppContext) {
    let cx = setup(cx);
    let btn_a = cx.debug_bounds("btn-a").expect("btn-a");
    // Hover near top-left corner of btn-a (not center) to prove anchoring uses trigger bounds, not cursor.
    cx.simulate_mouse_move(
        btn_a.origin + point(px(2.), px(2.)),
        None,
        Modifiers::default(),
    );
    draw(cx);
    rest(cx, 400);
    assert!(cx.debug_bounds("tooltip").is_none(), "not before 450ms");
    rest(cx, 60);
    let tip = cx.debug_bounds("tooltip").expect("shown after 450ms");
    assert!(
        tip.top() >= btn_a.bottom() + px(5.),
        "anchored ~6px below trigger: tip={tip:?} trigger={btn_a:?}"
    );
    let center_delta = (tip.center().x - btn_a.center().x).abs();
    assert!(
        center_delta <= px(2.),
        "horizontally centered under trigger: delta={center_delta:?}"
    );

    // Move to a trigger near the bottom edge -> flips above trigger.
    let btn_bottom = cx.debug_bounds("btn-bottom").expect("btn-bottom");
    cx.simulate_mouse_move(btn_bottom.center(), None, Modifiers::default());
    draw(cx);
    let flipped = cx
        .debug_bounds("tooltip")
        .expect("warm switch opens immediately");
    assert!(
        flipped.bottom() <= btn_bottom.top(),
        "flips above trigger when near bottom viewport edge: tip={flipped:?} trigger={btn_bottom:?}"
    );
}

#[gpui::test]
fn warmup_grace_period_switches_instantly_and_resets_after_cooldown_or_escape(
    cx: &mut TestAppContext,
) {
    let cx = setup(cx);
    let btn_a = cx.debug_bounds("btn-a").unwrap();
    let btn_b = cx.debug_bounds("btn-b").unwrap();

    // Initial hover on A waits 450ms.
    cx.simulate_mouse_move(btn_a.center(), None, Modifiers::default());
    draw(cx);
    rest(cx, 460);
    assert_eq!(tooltip_labels(cx), ["Show Agent"]);

    // Leave A into empty space for 100ms (< 300ms grace), then enter B -> opens immediately (0ms).
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::default());
    draw(cx);
    assert!(tooltip_labels(cx).is_empty());
    rest(cx, 100);
    cx.simulate_mouse_move(btn_b.center(), None, Modifiers::default());
    draw(cx);
    assert_eq!(
        tooltip_labels(cx),
        ["Source Control"],
        "within 300ms grace period switches immediately"
    );

    // Escape dismisses active hover tooltip and suppresses reopen while still on B.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(tooltip_labels(cx).is_empty(), "Escape hides hover tooltip");
    cx.simulate_mouse_move(
        btn_b.center() + point(px(1.), px(0.)),
        None,
        Modifiers::default(),
    );
    rest(cx, 500);
    assert!(
        tooltip_labels(cx).is_empty(),
        "stays dismissed after Escape until cursor leaves"
    );

    // Leave B and wait > 300ms -> grace period expires, re-entering A must wait 450ms again.
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::default());
    draw(cx);
    rest(cx, 350);
    cx.simulate_mouse_move(btn_a.center(), None, Modifiers::default());
    draw(cx);
    assert!(
        tooltip_labels(cx).is_empty(),
        "after cooldown expires, must wait full delay again"
    );
    rest(cx, 460);
    assert_eq!(tooltip_labels(cx), ["Show Agent"]);
}

#[gpui::test]
fn long_tooltip_respects_max_width_and_overflow_tooltip_skips_short_labels(
    cx: &mut TestAppContext,
) {
    let cx = setup(cx);
    let btn_long = cx.debug_bounds("btn-long").unwrap();
    cx.simulate_mouse_move(btn_long.center(), None, Modifiers::default());
    draw(cx);
    rest(cx, 460);
    let tip = cx.debug_bounds("tooltip").expect("long tooltip");
    assert!(
        tip.size.width <= px(TOOLTIP_MAX_WIDTH + 1.),
        "capped to max_w(280): width={:?}",
        tip.size.width
    );

    // Short non-overflowing label must not show an overflow tooltip.
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::default());
    draw(cx);
    rest(cx, 350);
    let short = cx.debug_bounds("overflow-short").unwrap();
    cx.simulate_mouse_move(short.center(), None, Modifiers::default());
    draw(cx);
    rest(cx, 500);
    assert!(
        cx.debug_bounds("tooltip").is_none(),
        "non-truncated label suppresses overflow tooltip"
    );

    // Long truncated label shows overflow tooltip.
    let long = cx.debug_bounds("overflow-long").unwrap();
    cx.simulate_mouse_move(long.center(), None, Modifiers::default());
    draw(cx);
    rest(cx, 460);
    assert!(
        cx.debug_bounds("tooltip").is_some(),
        "truncated label shows overflow tooltip"
    );
}
