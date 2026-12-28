use super::*;

// Synthetic window edges at the measured geometry, no personal pixel data.
fn window(w: usize, h: usize, rim: usize, top: usize, light: bool) -> Aperture {
    measure(w, h, |x, y| {
        assert!(x < w && y < h);
        let border = x == rim || x == w - 1 - rim || y == top || y == h - 1 - rim;
        let y = if border {
            64
        } else if x > rim && x < w - rim && y > top && y < h - rim {
            44
        } else {
            43
        };
        if light { 255 - y } else { y }
    })
}

#[test]
fn trims_apple_toolbar_and_rim_in_dark_and_light_mode() {
    for light in [true, false] {
        let a = window(634, 1398, 15, 75, light);
        assert_eq!((a.left, a.top, a.width, a.height), (18, 78, 598, 1302));
        assert!(a.phone_shape);
    }
}

#[test]
fn honors_actual_stroke_positions_at_other_scales_and_orientations() {
    let a = window(900, 1976, 19, 88, true);
    assert_eq!((a.left, a.top), (24, 93));
    let a = window(1338, 1398 - 704, 15, 75, false);
    assert_eq!((a.left, a.top, a.width, a.height), (19, 79, 1300, 596));
    let a = window(720, 1320, 17, 57, false);
    assert_eq!((a.left, a.top), (21, 61));
    assert!(!a.phone_shape);
}

#[test]
fn preserves_dialogs_unknown_geometry_and_bare_screen_content() {
    for (w, h) in [
        (0, 0),
        (32, 64),
        (850, 500),
        (510, 512),
        (600, 1300),
        (2048, 350),
        (390, 844),
    ] {
        assert_eq!(measure(w, h, |_, _| 30), Aperture::whole(w, h));
    }
    let a = measure(600, 1300, |x, _| if x == 20 { 250 } else { 0 });
    assert_eq!(a, Aperture::whole(600, 1300));
}

#[test]
fn dark_starting_frames_only_use_a_narrow_known_window_shape() {
    let a = measure(634, 1398, |_, _| 0);
    assert!(a.phone_shape && a.left >= 17 && a.top >= 77 && a.width > 590 && a.height > 1290);
    let a = measure(1338, 694, |_, _| 0);
    assert!(a.phone_shape && a.left >= 17 && a.top >= 77 && a.width > 1280 && a.height > 581);
}
