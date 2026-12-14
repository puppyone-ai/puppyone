use super::top_fade;
use core::prelude::v1::test;

#[test]
fn the_top_fade_follows_the_first_24px_of_scroll() {
    assert_eq!(top_fade(0., 400.), 0.);
    assert_eq!(top_fade(-12., 400.), 0.5);
    assert_eq!(top_fade(-300., 400.), 1.);
    assert_eq!(top_fade(-12., 1.), 0.);
}
