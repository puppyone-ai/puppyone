use super::*;
use core::prelude::v1::test;

const BASE: &str = "puppyone-preview://local/";

#[test]
fn the_policy_leads_the_head_and_the_page_keeps_its_own_markup() {
    let page = interactive_document(
        "<!doctype html><html><head><title>t</title></head><body><p>x</p></body></html>",
        BASE,
        INTERACTIVE_CSP,
        "<style id=\"s\"></style>",
    );
    let csp = page.find("Content-Security-Policy").unwrap();
    assert!(page.find("<head>").unwrap() < csp);
    assert!(csp < page.find("<title>").unwrap());
    assert!(page.contains("connect-src https:"));
    assert!(page.contains(&format!("<base href=\"{BASE}\" target=\"_self\">")));
    assert!(page.contains("<style id=\"s\"></style>"));
    assert!(page.ends_with("<body><p>x</p></body></html>"));
    assert!(interactive_document("<p>bare</p>", BASE, INTERACTIVE_CSP, "").starts_with("<meta"));
}

/// `allows original page scripts only in interaction mode while
/// retaining sandbox boundaries` (the boundaries): the page keeps its
/// scripts under an opaque-origin sandbox without top navigation,
/// connects only over https and loads local images and styles.
#[test]
fn page_scripts_run_inside_the_sandbox_boundaries() {
    let page = interactive_document(
        "<button onclick=\"this.textContent='Clicked'\">Click</button><script>window.pageReady=true</script>",
        BASE,
        INTERACTIVE_CSP,
        "",
    );
    assert!(page.contains("window.pageReady=true"));
    assert!(page.contains("script-src 'unsafe-inline' https: puppyone-preview: puppyone-local:"));
    assert!(page.contains("target=\"_self\""));
    let sandbox = INTERACTIVE_HEADER.split("; sandbox ").nth(1).unwrap();
    assert!(sandbox.contains("allow-scripts"));
    assert!(!sandbox.contains("allow-same-origin") && !sandbox.contains("allow-top-navigation"));
    let directive = |name: &str| {
        INTERACTIVE_CSP
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with(name))
            .unwrap()
    };
    assert_eq!(directive("connect-src"), "connect-src https:");
    assert!(directive("img-src").contains("puppyone-local:"));
    assert!(directive("style-src").contains("puppyone-local:"));
}

#[test]
fn base_and_refresh_leave_and_only_safe_bases_resolve() {
    let page = interactive_document(
        "<head><base href=\"assets/\"><base href=\"https://x.test/\"><meta http-equiv=\"Refresh\" content=\"0;url=https://x.test\"></head>",
        BASE,
        INTERACTIVE_CSP,
        "",
    );
    assert!(!page.contains("Refresh"));
    assert!(page.contains("<base href=\"puppyone-preview://local/assets/\" target=\"_self\">"));
    assert_eq!(page.matches("<base").count(), 1);
    for unsafe_base in ["file:///etc/", "javascript:alert(1)", "http://x.test/"] {
        let page = interactive_document(
            &format!("<base href='{unsafe_base}'>"),
            BASE,
            INTERACTIVE_CSP,
            "",
        );
        assert!(page.contains("<base target=\"_self\">"), "{unsafe_base}");
    }
    let https = interactive_document("<base href=https://cdn.test/a/>", BASE, INTERACTIVE_CSP, "");
    assert!(https.contains("<base href=\"https://cdn.test/a/\" target=\"_self\">"));
}

#[test]
fn script_text_comments_and_quoted_angles_are_not_tags() {
    let raw = "<head><!-- <base href=x> --><script>let s = '<base href=y>';</script>\
            <div title=\"a > b\"><base href=z></div></head>";
    let page = interactive_document(raw, BASE, INTERACTIVE_CSP, "");
    assert_eq!(base_href(raw).as_deref(), Some("z"));
    assert!(page.contains("<!-- <base href=x> -->"));
    assert!(page.contains("let s = '<base href=y>';"));
    assert!(page.contains("<div title=\"a > b\"></div>"));
    assert!(page.contains("<base href=\"puppyone-preview://local/z\" target=\"_self\">"));
}
