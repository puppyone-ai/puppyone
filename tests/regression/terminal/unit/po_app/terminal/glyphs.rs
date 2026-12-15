use super::*;
use core::prelude::v1::test;

#[test]
fn the_product_definitions_cover_frames_blocks_shades_and_powerline() {
    for glyph in [
        "─", "│", "╭", "╯", "═", "┼", "█", "▀", "░", "▓", "\u{e0b0}", "\u{e0bb}",
    ] {
        assert!(is_custom(glyph), "{glyph:?}");
    }
    for text in ["a", " ", "中", "→"] {
        assert!(!is_custom(text), "{text:?}");
    }
    // Rounded corners bend with the cell's aspect (`t`).
    let corner = &definitions().boxes["╭"][0];
    assert_eq!(corner.weight, 1.);
    assert!(
        corner
            .path
            .iter()
            .flat_map(|(_, n)| n)
            .any(|[_, _, c]| *c != 0.)
    );
}
