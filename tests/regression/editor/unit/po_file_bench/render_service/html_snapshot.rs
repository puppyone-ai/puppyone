use super::*;
use core::prelude::v1::test;

fn sample_colors(dark: bool) -> (String, String) {
    let t = crate::file_bench::tokens::Tokens::get(dark, Default::default());
    (
        super::super::hex(t.md.mermaid_background),
        super::super::hex(t.md.mermaid_text),
    )
}

#[test]
fn sandboxed_snapshot_document_strips_unsafe_directives_and_injects_strict_csp() {
    let (bg, fg) = sample_colors(true);
    let raw = r#"<!doctype html>
<html>
  <head>
    <base href="http://127.0.0.1:8080/">
    <meta http-equiv="refresh" content="0;url=https://evil.example/">
    <meta http-equiv="Content-Security-Policy" content="default-src *">
    <title>Revenue Dashboard</title>
  </head>
  <body><h1>Q4 KPI</h1></body>
</html>"#;

    let doc = build_sandboxed_snapshot_document(raw, true, &bg, &fg);
    assert!(!doc.contains("http://127.0.0.1"), "base tag stripped");
    assert!(!doc.contains("evil.example"), "meta refresh stripped");
    assert!(
        !doc.contains("default-src *"),
        "author CSP override stripped"
    );
    assert!(doc.contains(INNER_SANDBOX_CSP), "strict CSP injected");
    assert!(doc.contains("color-scheme:dark"), "dark mode injected");
    assert!(doc.contains("<h1>Q4 KPI</h1>"), "body preserved");

    // Outer page iframe MUST be opaque-origin (no allow-same-origin) and zero network.
    let page = outer_page();
    assert!(page.contains("sandbox=\"allow-scripts\""));
    assert!(!page.contains("allow-same-origin"));
    for blocked in ["http:", "https:", "file:"] {
        assert!(!OUTER_POLICY.contains(blocked), "outer blocks {blocked}");
        assert!(
            !INNER_SANDBOX_CSP.contains(blocked),
            "inner blocks {blocked}"
        );
    }
    assert!(OUTER_POLICY.contains("connect-src 'none'"));
    assert!(INNER_SANDBOX_CSP.contains("connect-src 'none'"));
    // WebKit inherits parent CSP onto `about:srcdoc` iframes; outer policy must
    // allow inherited inline scripts, data fonts, blob images, and `about:` frames
    // while keeping zero network access.
    assert!(OUTER_POLICY.contains("script-src 'unsafe-inline' puppyone-preview:"));
    assert!(OUTER_POLICY.contains("frame-src 'self' data: blob: about:"));
    assert!(OUTER_POLICY.contains("img-src data: blob:"));
    assert!(OUTER_POLICY.contains("font-src data:"));
}

#[test]
fn bare_html_fragments_wrap_cleanly_and_extract_titles() {
    let (bg, fg) = sample_colors(false);
    let fragment = "<div class=\"card\"><h1>Latency Overview</h1><p>p99 = 14ms</p></div>";
    assert_eq!(
        extract_html_title(fragment).as_deref(),
        Some("Latency Overview")
    );
    let doc = build_sandboxed_snapshot_document(fragment, false, &bg, &fg);
    assert!(doc.starts_with("<!doctype html><html><head>"));
    assert!(doc.contains(INNER_SANDBOX_CSP));
    assert!(doc.contains("p99 = 14ms"));

    let titled =
        "<html><head><title>Sales &amp; Growth</title></head><body><h1>Sub</h1></body></html>";
    assert_eq!(
        extract_html_title(titled).as_deref(),
        Some("Sales & Growth")
    );
}

#[test]
fn cache_key_varies_by_source_theme_and_dimensions_and_evicts_lru() {
    let (bg, fg) = sample_colors(false);
    let base = HtmlSnapshotRequest {
        source: "<div>A</div>".into(),
        background: bg,
        text_color: fg,
        dark: false,
        viewport_width: 800.,
        viewport_height: 500.,
        scale: 1.,
    };
    assert_eq!(cache_key(&base), cache_key(&base));
    assert_ne!(
        cache_key(&base),
        cache_key(&HtmlSnapshotRequest {
            dark: true,
            ..base.clone()
        })
    );
    assert_ne!(
        cache_key(&base),
        cache_key(&HtmlSnapshotRequest {
            viewport_width: 640.,
            ..base.clone()
        })
    );

    let mut service = Service::default();
    for n in 0..(MAX_ENTRIES as u64 + 6) {
        service.settle_key(n, HtmlSnapshotState::Failed("x".into()), 0);
    }
    assert_eq!(service.cache.len(), MAX_ENTRIES);
    assert!(!service.cache.contains_key(&0));
    assert!(service.cache.contains_key(&(MAX_ENTRIES as u64 + 5)));
}
