use super::*;
use core::prelude::v1::test;

/// `pane-preview-ipc` #1: a window that is gone, an empty target or a
/// window without content gives no bitmap.
#[test]
fn unavailable_windows_give_no_bitmap() {
    assert_eq!(
        capture(u32::MAX, (400., 240.), (0., 0., 20., 20.), (8, 8)),
        None
    );
    assert_eq!(capture(1, (400., 240.), (0., 0., 20., 20.), (0, 8)), None);
    assert_eq!(capture(1, (0., 0.), (0., 0., 20., 20.), (8, 8)), None);
}
