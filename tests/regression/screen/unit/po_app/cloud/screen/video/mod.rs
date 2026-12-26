use super::*;
use core::prelude::v1::test;

/// The preview shows the whole desktop at its own shape, centred.
#[test]
fn the_preview_shows_the_whole_desktop_centred() {
    let bounds = Bounds {
        origin: point(px(10.), px(20.)),
        size: size(px(272.), px(170.)),
    };
    let wide = contain(bounds, (4, 2)).unwrap();
    assert_eq!(wide.size.width, px(272.));
    assert_eq!(wide.size.height, px(136.));
    assert_eq!(wide.origin.y, px(37.));
    let square = contain(bounds, (100, 100)).unwrap();
    assert_eq!(square.size, size(px(170.), px(170.)));
    assert_eq!(square.origin.x, px(61.));
    assert!(contain(bounds, (0, 10)).is_none());
}
