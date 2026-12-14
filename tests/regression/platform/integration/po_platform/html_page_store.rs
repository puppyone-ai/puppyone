use super::*;

#[test]
fn an_allowance_is_per_page_text_and_the_most_recent_200_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let page = Path::new("/p/tracker.html");
    assert_eq!(grant(base, page), None);
    set_grant(base, page, Some("abc"), 1);
    assert_eq!(grant(base, page).as_deref(), Some("abc"));
    set_grant(base, page, None, 2);
    assert_eq!(grant(base, page), None);
    for i in 0..205u64 {
        set_grant(base, Path::new(&format!("/p/{i}.html")), Some("d"), i + 10);
    }
    assert_eq!(grants(base).len(), MAX_GRANTS);
    assert_eq!(grant(base, Path::new("/p/0.html")), None, "the oldest went");
    assert!(grant(base, Path::new("/p/204.html")).is_some());
}

#[test]
fn page_storage_keeps_strings_within_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let (base, page) = (dir.path(), Path::new("/p/notes.html"));
    assert!(set_page_storage(
        base,
        page,
        &serde_json::json!({ "theme": "dark" })
    ));
    assert_eq!(page_storage(base, page)["theme"], "dark");
    assert!(!set_page_storage(
        base,
        page,
        &serde_json::json!({ "n": 1 })
    ));
    let big = "x".repeat(MAX_PAGE_STORAGE_CHARACTERS);
    assert!(!set_page_storage(
        base,
        page,
        &serde_json::json!({ "k": big })
    ));
    assert_eq!(page_storage(base, page)["theme"], "dark", "unchanged");
    assert!(page_storage(base, Path::new("/p/other.html")).is_empty());
}
