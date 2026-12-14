use super::*;
use core::prelude::v1::test;

fn mermaid(source: &str, scale: f32) -> Request {
    Request {
        kind: Kind::Mermaid {
            config: serde_json::json!({"theme": "base"}),
        },
        source: source.into(),
        background: hex(theme(false).panel),
        scale,
    }
}

fn theme(dark: bool) -> MermaidTheme<'static> {
    let t = crate::file_bench::tokens::Tokens::get(dark, Default::default());
    MermaidTheme {
        background: t.md.mermaid_background,
        panel: t.md.mermaid_panel,
        text: t.md.mermaid_text,
        muted: t.md.mermaid_muted,
        accent: t.md.mermaid_accent,
        border: t.md.mermaid_border,
        success: t.md.mermaid_success,
        warning: t.md.mermaid_warning,
        danger: t.md.mermaid_danger,
        font_family: &t.md.mermaid_font,
        font_size: 15.,
    }
}

#[test]
fn the_diagram_theme_follows_the_product_snapshot() {
    let light = theme(false);
    let config = mermaid_config(&light);
    assert_eq!(config["darkMode"], false);
    assert_eq!(mermaid_config(&theme(true))["darkMode"], true);
    let font = config["fontFamily"].as_str().unwrap();
    assert!(
        font.starts_with(&crate::platform::fonts::css(
            &crate::platform::fonts::faces().sans.stack
        )) && !font.contains('\n'),
        "{font}"
    );
    let variables = &config["themeVariables"];
    assert_eq!(variables["primaryBorderColor"], hex(light.border));
    assert_eq!(variables["fontSize"], "15px");
    assert_eq!(variables["pie2"], hex(light.success));
    assert!(light.border.a < 1.);
    let border = hex(light.border);
    assert_eq!(
        hex(gpui::Rgba {
            a: 1.,
            ..light.border
        }),
        border
    );
    assert!(border.len() == 7 && border.starts_with('#'));
}

#[test]
fn what_is_drawn_names_the_cache_entry() {
    assert_eq!(key(&mermaid("graph TD", 1.)), key(&mermaid("graph TD", 1.)));
    assert_ne!(key(&mermaid("graph TD", 1.)), key(&mermaid("graph TD", 2.)));
    assert_ne!(key(&mermaid("graph TD", 1.)), key(&mermaid("graph LR", 1.)));
    let math = Request {
        kind: Kind::Math {
            display: true,
            color: hex(theme(false).text),
            font_size: 19.,
        },
        ..mermaid("graph TD", 1.)
    };
    assert_ne!(key(&math), key(&mermaid("graph TD", 1.)));
    let job: serde_json::Value = serde_json::from_str(&payload(7, &math)).unwrap();
    assert_eq!(job["kind"], "math");
    assert_eq!(job["id"], 7);
    assert_eq!(job["fontSize"], 19.);
}

#[test]
fn the_cache_forgets_the_least_recently_used_drawing() {
    let mut service = Service::default();
    for n in 0..(MAX_ENTRIES as u64 + 5) {
        service.settle_key(n, State::Failed("x".into()), 0);
    }
    assert_eq!(service.cache.len(), MAX_ENTRIES);
    assert!(!service.cache.contains_key(&0));
    assert!(service.cache.contains_key(&(MAX_ENTRIES as u64 + 4)));
}

#[test]
fn the_snapshot_page_never_scrolls() {
    // The native side sizes the hidden page to exactly the measured
    // drawing and snapshots it. KaTeX's display markup reaches a little
    // past that box; a page that could scroll then snapshots a shifted,
    // magnified drawing, and display formulas lost their lower and right
    // parts (`\frac{1}{3}`, a sum's lower limit).
    let page = page();
    let style = page.split("<style>").nth(1).unwrap();
    let root = style
        .split('}')
        .find(|rule| rule.starts_with("html,body{"))
        .unwrap();
    assert!(root.contains("overflow:hidden"), "{root}");
}

#[test]
fn the_page_loads_only_its_bundled_assets_and_fetches_nothing() {
    // `Mermaid host request boundary`: the page's only script, style
    // and font are the bundled ones it is served with.
    let page = page();
    let sources: Vec<&str> = page
        .split(['"', '\''])
        .filter(|s| s.contains("__assets__") || s.contains("://"))
        .collect();
    assert_eq!(
        sources,
        [
            "__assets__/render-service.css",
            "__assets__/render-service.js"
        ]
    );
    let directive = |name: &str| {
        POLICY
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with(name))
            .unwrap()
    };
    assert_eq!(directive("default-src"), "default-src 'none'");
    assert_eq!(directive("script-src"), "script-src puppyone-preview:");
    assert_eq!(directive("connect-src"), "connect-src 'none'");
    assert_eq!(directive("img-src"), "img-src data:");
    for blocked in ["file:", "https:", "http:"] {
        assert!(!POLICY.contains(blocked), "{blocked}");
    }
}

#[test]
fn unavailable_is_never_permanently_cached_and_superseded_jobs_skip() {
    let mut service = Service::default();
    service.cache.insert(
        42,
        Cached {
            state: State::Pending,
            used: u64::MAX,
            bytes: 0,
        },
    );
    service.settle_key(42, State::Unavailable, 0);
    assert!(
        !service.cache.contains_key(&42),
        "Unavailable must never remain cached"
    );

    let mut host_q = HostQueue::new();
    for (id, k) in [(1, 100u64), (2, 200u64)] {
        service.cache.insert(
            k,
            Cached {
                state: State::Pending,
                used: u64::MAX,
                bytes: 0,
            },
        );
        host_q.queue.push_back(Job {
            id,
            key: k,
            payload: String::new(),
            scale: 1.,
            cancelled: false,
        });
    }
    assert!(host_q.has_active_key(100));
    assert!(host_q.cancel_queued_key(100));
    assert!(!host_q.has_active_key(100));
    let next = host_q.pop_next_valid(&service.cache).expect("job 200");
    assert_eq!(
        next.key, 200,
        "cancelled job 100 skipped when queue advances"
    );
}
