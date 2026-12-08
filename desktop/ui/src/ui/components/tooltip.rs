//! Product tooltip popup (`DesktopTooltipLayer` / `tooltip.css`):
//! compact caption typography, 280px max width with clean wrapping, optional
//! right-aligned keyboard shortcut pill, subtle fade-in motion (respecting
//! reduced motion and skipping re-fade during warm toolbar switches),
//! `native_cover` reporting over system WebViews, and lazy overflow-only
//! measurement for truncated labels.
use super::surface::padding_box_fill;
use crate::{
    theme,
    ui::{appearance::ActiveAppearance, motion::Timeline, native_cover},
};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use std::time::Duration;

/// Outer corner radius of a product tooltip pill (`7px`, crisp macOS/Linear scale).
pub(crate) const TOOLTIP_RADIUS: f32 = 7.;
/// Maximum horizontal width before long paths or descriptions wrap cleanly.
pub(crate) const TOOLTIP_MAX_WIDTH: f32 = 280.;
/// Entrance fade-in duration on initial hover (skipped on warm switch & reduce motion).
const TOOLTIP_FADE_DURATION: Duration = Duration::from_millis(110);

/// Attach a product tooltip with text only.
pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| {
        let instant = window.tooltip_was_warm_switch() || cx.reduce_motion();
        tooltip_view(text.clone(), None, instant, cx)
    }
}

/// Attach a product tooltip with a right-aligned keyboard shortcut pill (e.g. `⌘J`).
pub fn tooltip_with_shortcut(
    text: impl Into<SharedString>,
    shortcut: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    let shortcut = shortcut.into();
    move |window, cx| {
        let instant = window.tooltip_was_warm_switch() || cx.reduce_motion();
        let shortcut = (!shortcut.trim().is_empty()).then(|| shortcut.clone());
        tooltip_view(text.clone(), shortcut, instant, cx)
    }
}

/// Returns `true` when `text` at `font_size` overflows `max_width_px` in the
/// active window UI font. Called lazily at hover time so scroll/render stays
/// free of per-cell CoreText shaping.
pub fn text_exceeds_width(text: &str, font_size: f32, max_width_px: f32, window: &Window) -> bool {
    if text.is_empty() || max_width_px <= 0. {
        return false;
    }
    let font = window.text_style().font();
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line =
        window
            .text_system()
            .shape_line(SharedString::from(text.to_owned()), px(font_size), &[run], None);
    f32::from(line.width) > max_width_px + 0.5
}

/// Attach an overflow-only tooltip for truncated labels (`maybe_tooltip`):
/// measures text lazily on hover and suppresses the popup when the full label
/// already fits inside `max_width_px`.
pub fn overflow_tooltip(
    text: impl Into<SharedString>,
    font_size: f32,
    max_width_px: f32,
) -> impl Fn(&mut Window, &mut App) -> Option<AnyView> + 'static {
    let text = text.into();
    move |window, cx| {
        if !text_exceeds_width(&text, font_size, max_width_px, window) {
            return None;
        }
        let instant = window.tooltip_was_warm_switch() || cx.reduce_motion();
        Some(tooltip_view(text.clone(), None, instant, cx))
    }
}

pub(super) fn tooltip_view(
    text: SharedString,
    shortcut: Option<SharedString>,
    instant: bool,
    cx: &mut App,
) -> AnyView {
    cx.new(|_| ProductTooltip::new(text, shortcut, instant)).into()
}

struct ProductTooltip {
    text: SharedString,
    shortcut: Option<SharedString>,
    fade: Option<Timeline>,
}

impl ProductTooltip {
    fn new(text: SharedString, shortcut: Option<SharedString>, instant: bool) -> Self {
        Self {
            text,
            shortcut,
            fade: (!instant).then(|| Timeline::start(TOOLTIP_FADE_DURATION)),
        }
    }
}

impl Render for ProductTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let ui = theme::ty().ui;
        let caption = ui.caption;
        let micro = ui.micro;

        let alpha = if cx.reduce_motion() {
            self.fade = None;
            1.
        } else if let Some(tl) = self.fade {
            let p = tl.time();
            // Ease-out cubic (`1 - (1 - t)^3`) starting softly above zero so frame 1 paints cleanly.
            let eased = 1. - (1. - p).powi(3);
            if tl.finished() {
                self.fade = None;
                1.
            } else {
                window.request_animation_frame();
                (0.15 + 0.85 * eased).min(1.)
            }
        } else {
            1.
        };

        let shortcut_bg = theme::mix(t.text, t.menu_bg, 0.09);
        let shortcut_fg = theme::mix(t.text, t.muted, 0.30);

        h_flex()
            .id("product-tooltip")
            .role(Role::Tooltip)
            .aria_label(self.text.clone())
            .test_support()
            .debug_selector(|| "tooltip".into())
            .relative()
            .opacity(alpha)
            .items_center()
            .gap(px(6.))
            .max_w(px(TOOLTIP_MAX_WIDTH))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(TOOLTIP_RADIUS))
            .border_1()
            .border_color(t.border)
            .shadow(vec![theme::elevation_low(&t)])
            .child(padding_box_fill(TOOLTIP_RADIUS, t.menu_bg))
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .flex_shrink(1.)
                    .text_size(px(caption))
                    .line_height(px(caption + 4.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.text)
                    .child(self.text.clone()),
            )
            .when_some(self.shortcut.clone(), |d, kbd| {
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(shortcut_bg)
                        .text_size(px(micro))
                        .line_height(px(micro + 3.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(shortcut_fg)
                        .whitespace_nowrap()
                        .child(kbd),
                )
            })
            .child(native_cover::reporter(0., TOOLTIP_RADIUS))
    }
}

#[cfg(test)]
mod component_tests {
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
}
