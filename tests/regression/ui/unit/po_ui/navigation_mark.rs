use super::tint_navigation_pixels;

#[test]
fn navigation_marks_share_one_ink_and_preserve_transparency() {
    let mut pixels = [12, 70, 80, 0, 55, 14, 240, 128, 241, 120, 50, 255];
    tint_navigation_pixels(&mut pixels, 0x8393a3ff);
    assert_eq!(
        pixels,
        [163, 147, 131, 0, 163, 147, 131, 128, 163, 147, 131, 255]
    );
}

#[test]
fn marks_on_light_and_dark_tiles_keep_only_the_symbol() {
    for (bg, fg) in [(0, 255), (255, 0)] {
        let mut pixels = [bg, bg, bg, 255, bg, bg, bg, 255, fg, fg, fg, 255];
        tint_navigation_pixels(&mut pixels, 0xa6a19afe);
        assert_eq!(
            pixels,
            [154, 161, 166, 0, 154, 161, 166, 0, 154, 161, 166, 254]
        );
    }
}

#[test]
fn bundled_raster_marks_have_visible_ink_and_open_space() {
    for asset in ["agents/hermes.png", "agents/workbuddy.png"] {
        let bytes = crate::assets::embedded(asset).expect("bundled provider logo");
        let mut pixels = image::load_from_memory(bytes)
            .unwrap()
            .into_rgba8()
            .into_raw();
        tint_navigation_pixels(&mut pixels, 0xa6a19aff);
        let visible = pixels.chunks_exact(4).filter(|p| p[3] >= 128).count();
        let total = pixels.len() / 4;
        assert!(
            (total / 20..total * 4 / 5).contains(&visible),
            "{asset}: {visible} of {total}"
        );
    }
}
