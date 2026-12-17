use super::toggle_left;
use core::prelude::v1::test;

#[test]
fn narrow_block_widths_clamp_toggle_left_to_zero() {
    assert_eq!(toggle_left(0.), 0.);
    assert_eq!(toggle_left(16.), 0.);
    assert_eq!(toggle_left(31.75), 0.);
    assert_eq!(toggle_left(32.), 0.);
    assert_eq!(toggle_left(100.), 68.);
}
