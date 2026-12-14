use core::prelude::v1::test;

/// This Mac answers the registration (IOKit's root power domain).
#[test]
fn this_mac_tells_its_sleep_and_wake() {
    assert!(super::watch(|_| {}));
}
