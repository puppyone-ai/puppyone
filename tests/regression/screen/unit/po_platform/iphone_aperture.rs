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

#[test]
fn connected_display_wins_over_a_fainter_outer_bezel() {
    let a = measure(670, 1470, |x, y| {
        if (7..663).contains(&x) && (40..1463).contains(&y) {
            180
        } else if x == 4 || x == 665 || y == 10 || y == 1465 {
            54
        } else {
            38
        }
    });
    assert_eq!((a.left, a.top), (11, 44));
    assert!(a.phone_shape);
}

#[test]
fn a_stable_transition_recalibrates_without_resize_or_jitter() {
    let size = (670, 1470);
    let mut tracker = Tracker::default();
    let setup = Aperture::whole(size.0, size.1);
    let live = setup.inset(10, 43).unwrap();
    assert_eq!(tracker.update(size, || setup), setup);
    assert_eq!(tracker.update(size, || live), setup);
    assert_eq!(tracker.update(size, || live), live);
    assert_eq!(tracker.update(size, || setup), live);
    // A dark screen can hide the rim and trigger a very different
    // fallback estimate. It must not replace an observed crop.
    let dark = measure(size.0, size.1, |_, _| 0);
    assert_ne!(dark, live);
    assert_ne!(dark, setup);
    for _ in 0..32 {
        assert_eq!(tracker.update(size, || dark), live);
    }
    let noise = setup.inset(11, 44).unwrap();
    for _ in 0..32 {
        assert_eq!(tracker.update(size, || noise), live);
    }
    let rotated = Aperture::whole(1470, 670);
    assert_eq!(tracker.update(rotated.source, || rotated), rotated);
}
