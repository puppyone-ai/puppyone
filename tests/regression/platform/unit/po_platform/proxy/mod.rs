use super::*;
use core::prelude::v1::test;

#[test]
fn loopback_urls_always_bypass_proxy() {
    for target in [
        "http://localhost:3000",
        "http://127.0.0.1:8080/a",
        "http://[::1]:8080/a",
        "ws://localhost.:80",
        "wss://127.0.0.2",
        "ws://[::ffff:127.0.0.1]",
    ] {
        assert!(is_loopback(&url::Url::parse(target).unwrap()));
    }
    for target in [
        "https://api.puppyone.ai/api/v1",
        "wss://localhost.example",
        "wss://10.0.0.1",
    ] {
        assert!(!is_loopback(&url::Url::parse(target).unwrap()));
    }
}

#[test]
fn parses_winhttp_and_pac_proxy_lists_by_scheme() {
    assert_eq!(
        parse_proxy_list("http=10.0.0.1:8080;https=10.0.0.2:8443", "https"),
        Some("http://10.0.0.2:8443".into())
    );
    assert_eq!(
        parse_proxy_list("http=10.0.0.1:8080;https=10.0.0.2:8443", "http"),
        Some("http://10.0.0.1:8080".into())
    );
    assert_eq!(
        parse_proxy_list("PROXY 10.0.0.3:3128; DIRECT", "https"),
        Some("http://10.0.0.3:3128".into())
    );
    assert_eq!(parse_proxy_list("DIRECT", "https"), None);
}

#[test]
fn bypass_list_matches_exact_suffix_wildcard_and_local() {
    let bypass = "localhost;*.corp.example;.internal.local;<local>";
    assert!(matches_bypass_list("localhost", bypass));
    assert!(matches_bypass_list("git.corp.example", bypass));
    assert!(matches_bypass_list("api.internal.local", bypass));
    assert!(matches_bypass_list("intranet", bypass));
    assert!(!matches_bypass_list("api.puppyone.ai", bypass));
    assert!(matches_bypass_list("anything.example", "*"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_pac_script_chooses_a_proxy_per_host() {
    let script = r#"function FindProxyForURL(url, host) {
            if (host == "example.com") return "PROXY 10.0.0.1:3128; DIRECT";
            return "DIRECT";
        }"#;
    assert_eq!(
        macos::evaluate_source(script, "https://example.com/a"),
        Some(Some("http://10.0.0.1:3128".into()))
    );
    assert_eq!(
        macos::evaluate_source(script, "https://other.test/"),
        Some(None)
    );
}
