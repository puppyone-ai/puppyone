use super::*;

#[test]
fn webview2_csp_and_html_adaptation_pins_exact_synthetic_origins() {
    let policy = "default-src 'none'; script-src puppyone-preview:; media-src puppyone-local:;";
    assert_eq!(
        adapt_csp_for_webview2(policy),
        "default-src 'none'; script-src http://puppyone-preview.local; media-src http://puppyone-local.local;"
    );
    let html = r#"<base href="puppyone-preview://local/"><img src="puppyone-local://local/a.png">"#;
    assert_eq!(
        adapt_html_for_webview2(html),
        r#"<base href="http://puppyone-preview.local/"><img src="http://puppyone-local.local/a.png">"#
    );
    assert_eq!(
        revert_synthetic_uri("http://puppyone-preview.local/__entry__"),
        Some((false, "puppyone-preview://local/__entry__".to_owned()))
    );
    assert_eq!(
        revert_synthetic_uri("http://puppyone-local.local/assets/a.png"),
        Some((true, "puppyone-local://local/assets/a.png".to_owned()))
    );
    assert_eq!(revert_synthetic_uri("https://example.com/"), None);
}
