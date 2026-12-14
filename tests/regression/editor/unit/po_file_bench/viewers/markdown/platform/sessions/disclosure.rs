use super::*;
use crate::file_bench::engines::text::anchor::Anchor;
use core::prelude::v1::test;

#[test]
fn disclosure_session_isolates_views_and_blocks_and_evicts_on_unmount() {
    let mut pane_a = WidgetStateStore::default();
    let mut pane_b = WidgetStateStore::default();
    let block = BlockId::new(1, Anchor::after(0, 0));

    assert!(!is_toggled(&mut pane_a, block, 0));
    assert!(!is_toggled(&mut pane_b, block, 0));

    assert!(toggle(&mut pane_a, block, 0));
    assert!(is_toggled(&mut pane_a, block, 0));
    assert!(
        !is_toggled(&mut pane_b, block, 0),
        "sibling pane must remain untouched"
    );

    pane_a.remove_ids(&[block]);
    assert!(!is_toggled(&mut pane_a, block, 0));
}
