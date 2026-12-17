use super::list_marker;
use core::prelude::v1::test;

/// `<ol type>` markers (`markdownHtmlRun.test.ts` #65 keeps `type="a"`).
#[test]
fn ordered_list_types_number_their_markers() {
    let markers = |kind: Option<&str>| (1..=4).map(|n| list_marker(n, kind)).collect::<Vec<_>>();
    assert_eq!(markers(Some("a")), ["a", "b", "c", "d"]);
    assert_eq!(markers(Some("A")), ["A", "B", "C", "D"]);
    assert_eq!(markers(Some("i")), ["i", "ii", "iii", "iv"]);
    assert_eq!(markers(Some("I")), ["I", "II", "III", "IV"]);
    assert_eq!(markers(None), ["1", "2", "3", "4"]);
    assert_eq!(list_marker(27, Some("a")), "aa");
}
