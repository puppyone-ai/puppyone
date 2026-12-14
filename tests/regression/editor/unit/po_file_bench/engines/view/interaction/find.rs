use super::find_all;

#[test]
fn matches_are_literal_case_insensitive_and_non_overlapping() {
    assert_eq!(find_all("Aa aA aaa", "aa"), vec![0..2, 3..5, 6..8]);
    assert_eq!(find_all("a.b a*b", "."), vec![1..2]);
    assert_eq!(find_all("Straße STRASSE", "straße"), vec![0..7]);
    assert_eq!(find_all("x", ""), Vec::<std::ops::Range<usize>>::new());
}
