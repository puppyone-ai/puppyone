//! The Host engine switch: off unless it says exactly `1`.
use super::*;
use core::prelude::v1::test;

#[test]
fn the_host_engine_is_off_unless_switched_on() {
    assert!(!switched_on(None));
    assert!(!switched_on(Some("")));
    assert!(!switched_on(Some("0")));
    assert!(!switched_on(Some("true")));
    assert!(switched_on(Some("1")));
    assert!(switched_on(Some(" 1\n")));
}
