use super::*;
use core::prelude::v1::test;

#[test]
fn every_agent_has_a_picture_and_only_coloured_ones_keep_their_colour() {
    let mut glyphs = Glyphs::default();
    for spec in po_provider_catalog::builtin_specs() {
        let key = spec.id.as_str();
        let Some(Glyph::Picture { png, .. }) = glyphs.get(key) else {
            panic!("{key} has no picture");
        };
        let image = image::load_from_memory(&png).unwrap().into_rgba8();
        assert!(image.width() <= EDGE, "{key}");
        assert_eq!(image.width(), image.height(), "{key} would be stretched");
        assert!(image.pixels().any(|p| p[3] > 200), "{key} is empty");
    }
    let ink = |glyphs: &mut Glyphs, key: &str| match glyphs.get(key) {
        Some(Glyph::Picture { ink, .. }) => ink,
        glyph => panic!("{key}: {glyph:?}"),
    };
    assert!(ink(&mut glyphs, "codex"), "black on black would be invisible");
    assert!(!ink(&mut glyphs, "claude"));
    // Its artwork is a tile. One ink would leave a blank square.
    assert!(!ink(&mut glyphs, "hermes"));
    assert_eq!(glyphs.get("nobody"), None);
}

#[test]
fn a_mark_is_one_ink_only_without_colour_or_a_tile() {
    let frame = |pixels: [[u8; 4]; 4]| DecodedFrame {
        width: 2,
        height: 2,
        bgra: pixels.concat(),
        delay_ms: 0,
    };
    let ink = |pixels| match picture(&frame(pixels)) {
        Some(Glyph::Picture { ink, .. }) => ink,
        glyph => panic!("{glyph:?}"),
    };
    let (none, black, red) = ([0; 4], [0, 0, 0, 255], [0, 0, 255, 255]);
    assert!(ink([black, none, black, none]));
    assert!(!ink([red, none, red, none]));
    assert!(!ink([black; 4]));
    let Some(Glyph::Picture { png, .. }) = picture(&frame([red, none, none, none])) else {
        panic!()
    };
    let image = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255], "red stays red");
}
