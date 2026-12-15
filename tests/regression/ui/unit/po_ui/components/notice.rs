use super::*;
use core::prelude::v1::test;

#[test]
fn tones_carry_the_product_glyphs() {
    assert_eq!(NoticeTone::Neutral.glyph(), None);
    assert_eq!(NoticeTone::Info.glyph(), Some("info"));
    assert_eq!(NoticeTone::Success.glyph(), Some("circle-check"));
    assert_eq!(NoticeTone::Warning.glyph(), Some("triangle-alert"));
    assert_eq!(NoticeTone::Danger.glyph(), Some("circle-alert"));
}
