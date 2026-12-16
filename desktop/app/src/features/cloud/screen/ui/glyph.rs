//! Vector `ScreenGlyph` matching `CloudComputerScreen.tsx` (`viewBox="0 0 20 16"`),
//! drawn above the main area's notices (`40×32`), plus a crisp vector IEC power
//! symbol for the monitor's hardware sleep/wake button.
use crate::theme;
use crate::theme::visuals;
use gpui::{IntoElement, ParentElement, PathBuilder, Rgba, Styled, canvas, div, point, px};
use std::f32::consts::PI;

pub(in crate::features::cloud::screen) fn screen_glyph(
    width: f32,
    height: f32,
    stroke: Rgba,
    active: bool,
) -> impl IntoElement {
    let sx = width / 20.;
    let sy = height / 16.;
    let s = sx.min(sy);
    let sw = if width > 24. { 1.1 * s } else { 1.3 * s };
    let fill = theme::fade(stroke, if active { 0.22 } else { 0.09 });

    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .left(px(1.5 * sx))
                .top(px(1.5 * sy))
                .w(px(17. * sx))
                .h(px(10.5 * sy))
                .rounded(px(visuals::corners().screen * s))
                .border(px(sw))
                .border_color(stroke)
                .bg(fill),
        )
        .child(
            div()
                .absolute()
                .left(px(10. * sx - sw * 0.5))
                .top(px(12. * sy))
                .w(px(sw))
                .h(px(2.5 * sy))
                .bg(stroke),
        )
        .child(
            div()
                .absolute()
                .left(px(7.25 * sx))
                .top(px(14.5 * sy - sw * 0.5))
                .w(px(5.5 * sx))
                .h(px(sw))
                .rounded(px(sw * 0.5))
                .bg(stroke),
        )
}

/// Crisp vector IEC 60417 power symbol (`⏻`) for the display sleep/wake switch.
pub(super) fn power_glyph(size_px: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let r = (size_px * 0.36).max(2.5);
            let stroke = (size_px * 0.125).clamp(1.25, 1.75);

            // Open circular ring leaving a clean gap around 12 o'clock (-90 deg).
            let start = -PI * 0.5 + 0.58;
            let end = PI * 1.5 - 0.58;
            let steps = 24;
            let mut ring = PathBuilder::stroke(px(stroke));
            for i in 0..=steps {
                let a = start + (end - start) * (i as f32 / steps as f32);
                let pt = point(px(cx + r * a.cos()), px(cy + r * a.sin()));
                if i == 0 {
                    ring.move_to(pt);
                } else {
                    ring.line_to(pt);
                }
            }
            if let Ok(path) = ring.build() {
                window.paint_path(path, color);
            }

            // Vertical stem centered at 12 o'clock.
            let mut stem = PathBuilder::stroke(px(stroke));
            stem.move_to(point(px(cx), px(cy - r * 1.15)));
            stem.line_to(point(px(cx), px(cy - r * 0.08)));
            if let Ok(path) = stem.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(size_px))
    .flex_shrink_0()
}
