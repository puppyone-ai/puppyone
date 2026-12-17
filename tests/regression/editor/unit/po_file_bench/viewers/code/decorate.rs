use super::*;

#[test]
fn brackets_match_with_nesting_from_either_side() {
    let text = "f(a[b](c))";
    assert_eq!(brackets(text, 2), Some(Brackets::Matched(1..2, 9..10)));
    assert_eq!(brackets(text, 10), Some(Brackets::Matched(9..10, 1..2)));
    assert_eq!(brackets(text, 4), Some(Brackets::Matched(3..4, 5..6)));
    assert_eq!(brackets("x)", 2), Some(Brackets::Unmatched(1..2)));
    assert_eq!(brackets("abc", 1), None);

    let buf = Buffer::new(text);
    assert_eq!(
        brackets_in_buffer(&buf, 2),
        Some(Brackets::Matched(1..2, 9..10))
    );
}

#[test]
fn selection_matches_and_trailing_whitespace() {
    let text = "let foo = foo + foo;\nfoo";
    assert_eq!(selection_matches(text, 4..7), vec![10..13, 16..19, 21..24]);
    assert!(selection_matches(text, 4..5).is_empty());
    assert!(selection_matches("a b\nc", 0..5).is_empty());
    assert_eq!(trailing_whitespace("a  \nb\t\nc"), vec![1..3, 5..6]);
}

#[test]
fn indent_guides_match_ts_contract_and_cap_at_sixteen_columns() {
    assert_eq!(
        indent_guide_offsets("      return value", 2, 2),
        vec![0, 2, 4]
    );
    assert!(indent_guide_offsets(" return value", 2, 2).is_empty());
    assert_eq!(indent_guide_offsets("\t\tpass", 4, 4), vec![0, 1]);
    assert_eq!(indent_guide_offsets("  value  ", 2, 2), vec![0]);

    let deep = format!("{}x", "  ".repeat(25));
    let guides = indent_guide_offsets(&deep, 2, 2);
    assert_eq!(guides.len(), MAX_INDENT_GUIDES);
    assert_eq!(guides.last(), Some(&(2 * (MAX_INDENT_GUIDES - 1))));
}
