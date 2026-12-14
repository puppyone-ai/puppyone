use super::*;
use core::prelude::v1::test;

#[test]
fn the_fade_comes_in_over_the_first_24px_of_scroll() {
    assert_eq!(strength(0.), 0.);
    assert_eq!(strength(-5.), 0.);
    assert_eq!(strength(12.), 0.5);
    assert_eq!(strength(24.), 1.);
    assert_eq!(strength(400.), 1.);
}
