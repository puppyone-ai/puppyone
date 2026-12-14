//! Pure, OS-agnostic frame occlusion compositor for embedded native WebViews.
//!
//! Translates window-coordinate [`FrameOcclusion`] snapshots reported by
//! `po-ui::native_surface` into view-local [`LocalOcclusion`] instructions that
//! separate:
//! - `visual_holes`: opaque floating surfaces (menus, popovers, tooltips, find
//!   bars) that require BOTH visual masking (`CAShapeLayer` on macOS) and
//!   pointer pass-through (or temporary hide on non-cutout backends).
//! - `passthrough_rects`: union of `visual_holes` and transparent hit lanes
//!   (`ResizeHandle`) that require pointer pass-through ONLY, with zero visual
//!   mask cutout and never hiding WebView2 on Windows.
//! - `drag_shield`: window-wide pointer pass-through while a pane or split
//!   resize drag is active.
use crate::ui::native_surface::{Cutout, FrameOcclusion};

/// Computed occlusion instructions in a single native view's own top-left
/// logical coordinate space.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocalOcclusion {
    /// Floating-surface visual cutouts (`x, y, w, h, radius`).
    pub visual_holes: Vec<[f32; 5]>,
    /// Regions where pointer hit-testing must pass through to GPUI (`x, y, w, h`).
    pub passthrough_rects: Vec<[f32; 4]>,
    /// Active drag-resize shield: pass all pointer events through this view.
    pub drag_shield: bool,
    /// Logical `(width, height)` of the view when `visual_holes` were computed.
    pub size: (f32, f32),
}

/// Whether `cutout` covers the entire window rectangle `(x, y, w, h)`.
pub(crate) fn covers(cutout: &Cutout, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
    let b = cutout.bounds;
    f32::from(b.origin.x) <= x + 0.5
        && f32::from(b.origin.y) <= y + 0.5
        && f32::from(b.origin.x + b.size.width) >= x + w - 0.5
        && f32::from(b.origin.y + b.size.height) >= y + h - 0.5
}

/// Whether local point `(x, y)` (from top-left) lies inside one of `holes`
/// (`x, y, w, h`).
pub(crate) fn in_holes(holes: &[[f32; 4]], x: f32, y: f32) -> bool {
    holes
        .iter()
        .any(|&[hx, hy, hw, hh]| x >= hx && x < hx + hw && y >= hy && y < hy + hh)
}

/// Whether a pointer at local `(x, y)` should pass through to GPUI rather than
/// hitting the native WebView.
pub(crate) fn passes_through(local: &LocalOcclusion, x: f32, y: f32) -> bool {
    local.drag_shield || in_holes(&local.passthrough_rects, x, y)
}

fn intersect_local(
    origin_x: f32,
    origin_y: f32,
    width: f32,
    height: f32,
    (vx, vy, vw, vh): (f32, f32, f32, f32),
) -> Option<[f32; 4]> {
    let ix = origin_x.max(vx);
    let iy = origin_y.max(vy);
    let right = (origin_x + width).min(vx + vw);
    let bottom = (origin_y + height).min(vy + vh);
    (right - ix >= 1. && bottom - iy >= 1.).then_some([origin_x - vx, origin_y - vy, width, height])
}

/// Projects window-space `occlusion` into local instructions for a native view
/// occupying `view_rect` (`x, y, w, h`).
///
/// Returns `None` when a `VisualHole` completely covers `view_rect`, signaling
/// that the native view should hide cleanly while obscured.
pub(crate) fn resolve_local(
    occlusion: &FrameOcclusion,
    view_rect: (f32, f32, f32, f32),
) -> Option<LocalOcclusion> {
    let (_, _, w, h) = view_rect;
    if occlusion
        .visual_holes
        .iter()
        .any(|c| covers(c, view_rect))
    {
        return None;
    }

    let mut visual_holes = Vec::new();
    let mut passthrough_rects = Vec::new();

    for c in &occlusion.visual_holes {
        if let Some([lx, ly, lw, lh]) = intersect_local(
            f32::from(c.bounds.origin.x),
            f32::from(c.bounds.origin.y),
            f32::from(c.bounds.size.width),
            f32::from(c.bounds.size.height),
            view_rect,
        ) {
            visual_holes.push([lx, ly, lw, lh, c.radius]);
            passthrough_rects.push([lx, ly, lw, lh]);
        }
    }

    for lane in &occlusion.pointer_passthrough {
        if let Some(rect) = intersect_local(
            f32::from(lane.origin.x),
            f32::from(lane.origin.y),
            f32::from(lane.size.width),
            f32::from(lane.size.height),
            view_rect,
        ) {
            passthrough_rects.push(rect);
        }
    }

    Some(LocalOcclusion {
        visual_holes,
        passthrough_rects,
        drag_shield: occlusion.drag_shield,
        size: (w, h),
    })
}

#[cfg(test)]
#[path = "../../../../tests/regression/editor/unit/po_file_bench/web_host/compositor.rs"]
mod unit_tests;
