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
#[path = "../../../../../tests/regression/ui/component/po_ui/components/tooltip.rs"]
mod component_tests;
