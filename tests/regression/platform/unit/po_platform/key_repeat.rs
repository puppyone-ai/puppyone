use super::*;
use core::prelude::v1::test;

/// Off the main thread there is no key event: a press, not a repeat.
#[test]
fn a_keystroke_outside_a_key_event_is_a_press() {
    assert!(!repeating());
    test_support::simulate(true);
    assert!(repeating());
    test_support::simulate(false);
    assert!(!repeating());
}
