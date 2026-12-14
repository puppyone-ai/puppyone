//! Declarative GPUI reporter elements for [`super::region`].
use super::region::{report, report_drag_shield, report_passthrough};
use gpui::*;

/// An empty element over its positioned parent, `inset` within each edge,
/// that reports a [`super::Cutout`] (`VisualHole`) as it prepaints.
pub fn reporter(inset: f32, radius: f32) -> impl IntoElement {
    visual_hole(inset, radius)
}

/// Semantic alias for [`reporter`]: reports a floating surface needing both a
/// visual mask cutout and pointer pass-through.
pub fn visual_hole(inset: f32, radius: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| report(window, bounds, radius),
        |_, _, _, _| {},
    )
    .absolute()
    .top(px(inset))
    .left(px(inset))
    .right(px(inset))
    .bottom(px(inset))
}

/// An empty element over its positioned parent, `inset` within each edge,
/// that reports a pointer-only pass-through lane (no visual hole, never hides
/// WebView2 on Windows).
pub fn pointer_passthrough(inset: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| report_passthrough(window, bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .top(px(inset))
    .left(px(inset))
    .right(px(inset))
    .bottom(px(inset))
}

/// Zero-size element that activates the window-wide [`super::FrameOcclusion::drag_shield`]
/// for the current frame while a pane or split resize drag is in progress.
pub fn drag_shield() -> impl IntoElement {
    canvas(
        |_, window, _| report_drag_shield(window),
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}
