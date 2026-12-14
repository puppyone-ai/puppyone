use super::allow_navigation;

#[test]
fn locked_host_allows_about_srcdoc_and_blocks_external_or_file_navigation() {
    assert!(allow_navigation("about:blank", true, false, &None));
    assert!(allow_navigation("about:srcdoc", true, false, &None));
    assert!(!allow_navigation(
        "https://evil.example/",
        true,
        false,
        &None
    ));
    assert!(!allow_navigation(
        "http://127.0.0.1:8080/",
        true,
        false,
        &None
    ));
    assert!(!allow_navigation("file:///etc/passwd", true, false, &None));
}
