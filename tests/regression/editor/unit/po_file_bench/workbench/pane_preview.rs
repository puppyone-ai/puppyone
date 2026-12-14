use super::*;
use core::prelude::v1::test;

/// `paneMovePreview.test.ts` #0 (size) and `pane-preview-ipc.mjs` #0–#1.
#[test]
fn previews_keep_the_panes_shape_and_captures_stay_in_the_window() {
    assert_eq!(preview_size(400., 600.), size(104., 156.));
    assert_eq!(preview_size(640., 420.), size(230., 151.));
    let rect = normalize_capture_rect(
        Bounds {
            origin: point(-10., 10.),
            size: size(500., 300.),
        },
        Some(size(400., 240.)),
    )
    .unwrap();
    assert_eq!(
        rect,
        CaptureRect {
            x: 0,
            y: 10,
            width: 400,
            height: 230
        }
    );
    assert_eq!(bitmap_size(rect), (144, 83));
    let bounds = |w: f32, h: f32| Bounds {
        origin: point(0., 0.),
        size: size(w, h),
    };
    assert_eq!(
        normalize_capture_rect(bounds(0., 20.), Some(size(400., 240.))),
        None
    );
    assert_eq!(normalize_capture_rect(bounds(20., 20.), None), None);
}
