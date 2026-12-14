use super::find;

#[test]
fn literals_follow_the_lezer_extension() {
    let s = "see https://example.com/a(b). and www.x.org, me@mail.co. not_a_url";
    let found: Vec<&str> = find(s).into_iter().map(|r| &s[r]).collect();
    assert_eq!(
        found,
        vec!["https://example.com/a(b)", "www.x.org", "me@mail.co"]
    );
    assert!(find("x.y").is_empty());
    assert!(find("www.a_b.com").is_empty());
}
