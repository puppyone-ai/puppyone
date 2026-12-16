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

#[test]
fn community_webviews_stay_on_the_approved_origin() {
    let url = url::Url::parse("https://video.example/watch").unwrap();
    let content = crate::platform::webview::Content::same_origin_page(&url);
    assert!(content.locked && content.entry.is_live_url());
    assert!(content.ipc.is_none() && content.root.is_none() && content.source.is_none());
    let scope = content.frames;
    assert!(allow_navigation(
        "https://video.example/next",
        true,
        true,
        &scope
    ));
    for url in [
        "http://video.example/",
        "https://video.example:8443",
        "https://video.example.evil.org/",
        "file:///tmp/page",
        "puppyone://open",
        "https://elsewhere.example/",
    ] {
        assert!(!allow_navigation(url, true, true, &scope), "{url}");
    }
    assert!(!allow_navigation(
        "https://video.example/",
        true,
        true,
        &None
    ));
    assert!(allow_navigation(
        "http://localhost:3000",
        false,
        true,
        &None
    ));
}
