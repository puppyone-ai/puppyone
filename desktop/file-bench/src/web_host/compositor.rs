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
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui::{Bounds, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<gpui::Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn only_a_visual_hole_over_the_whole_view_covers_it() {
        let shape = |x: f32, y: f32, w: f32, h: f32| Cutout {
            bounds: rect(x, y, w, h),
            radius: 0.,
        };
        let view = (300., 40., 700., 760.);
        assert!(covers(&shape(0., 0., 1280., 800.), view));
        assert!(covers(&shape(300.2, 40., 699.9, 760.), view));
        assert!(!covers(&shape(320., 60., 224., 300.), view));
        assert!(!covers(&shape(0., 40., 1280., 700.), view));
    }

    #[test]
    fn the_pointer_passes_through_only_the_holes() {
        let holes = [[20., 10., 224., 300.], [400., 0., 40., 40.]];
        assert!(in_holes(&holes, 20., 10.));
        assert!(in_holes(&holes, 100., 200.));
        assert!(in_holes(&holes, 439., 39.));
        assert!(!in_holes(&holes, 244., 100.));
        assert!(!in_holes(&holes, 100., 310.));
        assert!(!in_holes(&[], 100., 100.));
    }

    #[test]
    fn resize_sash_passthrough_creates_zero_visual_holes_and_never_hides_view() {
        // Right sidebar WebView occupies [721, 0, 559, 800]; right-sash straddles [716, 0, 8, 800].
        let view = (721., 0., 559., 800.);
        let occlusion = FrameOcclusion {
            visual_holes: vec![],
            pointer_passthrough: vec![rect(716., 0., 8., 800.)],
            drag_shield: false,
        };
        let local = resolve_local(&occlusion, view).expect("passthrough never hides view");
        assert!(
            local.visual_holes.is_empty(),
            "transparent sash must not punch a visual cutout into HTML content"
        );
        assert_eq!(local.passthrough_rects, vec![[-5., 0., 8., 800.]]);
        // Local x = 0..3 (window x = 721..724) passes through to GPUI; x = 10 stays in WebView.
        assert!(passes_through(&local, 1.5, 400.));
        assert!(!passes_through(&local, 10., 400.));
    }

    #[test]
    fn visual_hole_and_passthrough_compose_independently() {
        let view = (721., 0., 559., 800.);
        let occlusion = FrameOcclusion {
            visual_holes: vec![Cutout {
                bounds: rect(800., 50., 200., 120.),
                radius: 8.,
            }],
            pointer_passthrough: vec![rect(716., 0., 8., 800.)],
            drag_shield: false,
        };
        let local = resolve_local(&occlusion, view).unwrap();
        assert_eq!(local.visual_holes, vec![[79., 50., 200., 120., 8.]]);
        assert_eq!(
            local.passthrough_rects,
            vec![[79., 50., 200., 120.], [-5., 0., 8., 800.]]
        );
        assert!(passes_through(&local, 100., 80.));
        assert!(passes_through(&local, 2., 300.));
        assert!(!passes_through(&local, 50., 300.));
    }

    #[test]
    fn drag_shield_passes_every_point_through_without_visual_mask() {
        let view = (721., 0., 559., 800.);
        let occlusion = FrameOcclusion {
            visual_holes: vec![],
            pointer_passthrough: vec![],
            drag_shield: true,
        };
        let local = resolve_local(&occlusion, view).expect("drag shield keeps view visible");
        assert!(local.visual_holes.is_empty());
        assert!(local.drag_shield);
        assert!(passes_through(&local, 250., 400.));
    }

    #[test]
    fn full_view_visual_hole_returns_none_while_full_passthrough_keeps_visible() {
        let view = (300., 40., 700., 760.);
        let covered = FrameOcclusion {
            visual_holes: vec![Cutout {
                bounds: rect(0., 0., 1280., 800.),
                radius: 0.,
            }],
            ..Default::default()
        };
        assert!(resolve_local(&covered, view).is_none());

        let passthrough_only = FrameOcclusion {
            pointer_passthrough: vec![rect(0., 0., 1280., 800.)],
            ..Default::default()
        };
        assert!(resolve_local(&passthrough_only, view).is_some());
    }
}
