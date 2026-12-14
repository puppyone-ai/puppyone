use super::*;
use core::prelude::v1::test;

/// `markdownInlineViewportSession.test.ts` #4.
#[test]
fn every_rtl_scroll_model_normalizes_to_zero_at_the_inline_start() {
    let max = 400.;
    for rtl in [
        RtlScroll::Negative,
        RtlScroll::PositiveAscending,
        RtlScroll::PositiveDescending,
    ] {
        for logical in [0., 75., max] {
            let raw = denormalize(logical, max, Direction::Rtl, rtl);
            assert_eq!(normalize(raw, max, Direction::Rtl, rtl), logical, "{rtl:?}");
        }
    }
    assert_eq!(
        normalize(75., max, Direction::Ltr, RtlScroll::Negative),
        75.
    );
}

/// #5.
#[test]
fn the_table_offset_maps_proportionally_onto_a_differently_sized_scrollbar() {
    assert_eq!(map_offset(0., 1200., 800.), 0.);
    assert_eq!(map_offset(600., 1200., 800.), 400.);
    assert_eq!(map_offset(1200., 1200., 800.), 800.);
    assert_eq!(map_offset(200., 0., 800.), 0.);
}

#[test]
fn anchors_restore_the_offset_and_reveal_scrolls_as_little_as_possible() {
    let g = Geometry::new(vec![100.; 6], 602., 300., 40.);
    assert_eq!((g.max, g.viewport), (302., 380.));
    for at in [0., 1., 55., 140., 302.] {
        assert!((offset(position(at, &g), &g) - at).abs() < 1e-3, "{at}");
    }
    assert_eq!(position(0.2, &g), Position::Start);
    // Column 4 (content 441..541) is past the scrollport's end at 0.
    assert_eq!(reveal(0., 4, &g), 161.);
    // Already visible: no scroll.
    assert_eq!(reveal(161., 3, &g), 161.);
    // Column 0 starts before the current offset.
    assert_eq!(reveal(161., 0, &g), 41.);
}
