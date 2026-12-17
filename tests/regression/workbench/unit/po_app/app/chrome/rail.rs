use super::*;
use core::prelude::v1::test;
/// `derives a stable Unicode grapheme from the Project identity`, and
/// `preserves existing slots when the active and recent Project order
/// changes`.
#[test]
fn rail_marks_take_a_grapheme_and_keep_their_slots() {
    let fallback = std::path::Path::new("/projects/fallback");
    assert_eq!(initial("  项目", fallback), "项");
    assert_eq!(initial("🧠 Lab", fallback), "🧠");
    assert_eq!(initial("e\u{301}clair", fallback), "E\u{301}");
    assert_eq!(initial("", std::path::Path::new("/projects/traction")), "T");
    let path = |p: &str| PathBuf::from(p);
    let (a, b, c) = (path("/a"), path("/b"), path("/c"));
    let first = merge_slots(&[], &[a.clone(), b.clone()]);
    assert_eq!(first, [a.clone(), b.clone()]);
    assert_eq!(
        merge_slots(&first, &[b.clone(), a.clone()]),
        [a.clone(), b.clone()]
    );
    assert_eq!(
        merge_slots(&first, &[c.clone(), b.clone()]),
        [b.clone(), c.clone()]
    );
}
