use super::*;
use core::prelude::v1::test;
#[test]
fn initials_and_easing_follow_the_product() {
    assert_eq!(initials("Claude Code"), "CC");
    assert_eq!(initials("Cursor Agent CLI"), "CA");
    assert_eq!(initials("codex"), "C");
    assert!((ease_in_out(0.5) - 0.5).abs() < 1e-3);
    assert!(ease_in_out(0.25) < 0.25 && ease_in_out(0.75) > 0.75);
    assert!(ease_in_out(0.).abs() < 1e-6 && (ease_in_out(1.) - 1.).abs() < 1e-6);
}
