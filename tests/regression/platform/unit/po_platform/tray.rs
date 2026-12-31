use super::*;
use core::prelude::v1::test;

#[test]
fn the_count_disappears_at_zero_and_stops_at_ninety_nine() {
    assert_eq!(count_label(0), "");
    assert_eq!(count_label(1), "1");
    assert_eq!(count_label(99), "99");
    assert_eq!(count_label(100), "99+");
}

#[test]
#[cfg(any(target_os = "macos", windows))]
fn the_menu_bar_tile_is_sixteen_points_with_the_flat_one_cut_out() {
    let icon = mark::draw(mark::TEMPLATE, 36, 36).unwrap();
    let alpha = |x: u32, y: u32| icon.pixel(x, y).unwrap().alpha();
    // Two pixels of air on every side, at two pixels per point.
    for i in 0..36 {
        assert_eq!([alpha(i, 1), alpha(i, 34), alpha(1, i), alpha(34, i)], [0; 4]);
    }
    assert_eq!([alpha(18, 2), alpha(18, 33), alpha(2, 18), alpha(33, 18)], [255; 4]);
    // The new stem is very slightly slanted. Allow antialiasing on its edges.
    assert_eq!([alpha(16, 20), alpha(25, 20)], [255; 2]);
    assert!((18..24).all(|x| alpha(x, 20) == 0));
    assert_eq!(alpha(13, 13), 0);
    assert_eq!(alpha(13, 20), 255);
    // Room for the count is added at the right only.
    let wide = mark::draw(mark::TEMPLATE, 40, 36).unwrap();
    for y in 0..36 {
        for x in 0..40 {
            let expected = if x < 36 { alpha(x, y) } else { 0 };
            assert_eq!(wide.pixel(x, y).unwrap().alpha(), expected);
        }
    }
}

#[test]
#[cfg(any(target_os = "macos", windows))]
fn the_notification_icon_shows_news_as_a_dot_and_away_in_grey() {
    let pixels = |new, away| {
        let png = mark::notification(new, away).unwrap();
        image::load_from_memory(&png).unwrap().to_rgba8()
    };
    let colour = |p: &image::Rgba<u8>| p[0].abs_diff(p[2]) > 60;
    let idle = pixels(false, false);
    assert_eq!(idle.get_pixel(6, 24).0, [255, 255, 255, 255]);
    assert_eq!(idle.get_pixel(28, 24).0, [255, 122, 0, 255]);
    let new = pixels(true, false);
    assert_eq!(new.get_pixel(39, 9).0, [35, 155, 255, 255]);
    assert_eq!(new.get_pixel(39, 18).0[3], 0);
    assert_eq!(new.get_pixel(6, 24), idle.get_pixel(6, 24));
    assert!(pixels(false, true).pixels().all(|p| !colour(p)));
}
