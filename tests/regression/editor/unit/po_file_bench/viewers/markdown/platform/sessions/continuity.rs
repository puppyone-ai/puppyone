use super::*;
use core::prelude::v1::test;

#[test]
fn a_cell_edit_is_inside_and_a_replacement_from_the_start_is_not() {
    let table = 10..40;
    let cell = ChangeSet::replace(14..16, "xyz");
    assert!(touches(&cell, &table) && inside(&cell, &table));
    let rewrite = ChangeSet::replace(10..40, "| a |");
    assert!(touches(&rewrite, &table) && !inside(&rewrite, &table));
    let before = ChangeSet::replace(10..10, "intro\n");
    assert!(!touches(&before, &table));
    let after = ChangeSet::replace(40..40, "\n");
    assert!(!touches(&after, &table));
    let across = ChangeSet::replace(30..45, "");
    assert!(touches(&across, &table) && !inside(&across, &table));
}
