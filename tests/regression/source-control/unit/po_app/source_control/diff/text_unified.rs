use super::*;
use core::prelude::v1::test;

#[test]
fn tabs_expand_to_eight_column_stops() {
    assert_eq!(expand_tabs("a\tb"), "a       b");
    assert_eq!(expand_tabs("\t\tx"), " ".repeat(16) + "x");
    assert_eq!(expand_tabs("plain"), "plain");
}
