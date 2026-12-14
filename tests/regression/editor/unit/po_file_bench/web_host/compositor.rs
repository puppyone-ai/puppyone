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
