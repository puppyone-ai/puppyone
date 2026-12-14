use super::*;
use core::prelude::v1::test;

#[test]
fn every_moment_has_its_hold_and_the_picture_steps_down_with_the_window() {
    assert_eq!(MOMENTS.len(), HOLDS.len());
    assert_eq!(layout(1280.).picture.side, 270.);
    assert_eq!(layout(1039.).picture.side, 250.);
    let narrow = layout(720.);
    assert_eq!((narrow.picture.side, narrow.column), (220., 340.));
    // The smallest window still holds the picture beside the column.
    assert!(narrow.picture.side + narrow.gap + narrow.column <= 720. - 2. * 28.);
}
