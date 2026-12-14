use super::*;
use core::prelude::v1::test;

fn local_proxy(_: &url::Url) -> Option<String> {
    Some("http://127.0.0.1:1082".into())
}
fn no_proxy(_: &url::Url) -> Option<String> {
    None
}
/// What a fake-IP proxy's DNS answers for every name.
fn fake_ip_dns(_: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::new("198.18.0.37".parse().unwrap(), port)])
}
fn public_dns(_: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::new(
        "93.184.216.34".parse().unwrap(),
        port,
    )])
}
const PROXIED: Network = Network {
    proxy_for: local_proxy,
    resolve: fake_ip_dns,
};
const DIRECT: Network = Network {
    proxy_for: no_proxy,
    resolve: fake_ip_dns,
};

#[test]
fn a_system_proxy_carries_remote_images_past_fake_ip_dns() {
    let href = "https://img.shields.io/badge/license-MIT-blue.svg";
    // 1. With a proxy the fake-IP answer is never consulted.
    match route_remote(href, PROXIED) {
        Ok(RemoteRoute::Proxied { url, proxy }) => {
            assert_eq!(url.as_str(), href);
            assert_eq!(proxy, "http://127.0.0.1:1082");
        }
        other => panic!("expected a proxied route, got {other:?}"),
    }
    // 2. Without one the same answer is a private address and blocks.
    let blocked = route_remote(href, DIRECT).unwrap_err();
    assert_eq!(blocked.as_ref(), "Blocked private or loopback address");
    // Control: a direct route to a public answer is pinned to it.
    let public = Network {
        proxy_for: no_proxy,
        resolve: public_dns,
    };
    match route_remote(href, public) {
        Ok(RemoteRoute::Direct(endpoint)) => {
            assert_eq!(endpoint.host, "img.shields.io");
            assert_eq!(
                endpoint.addrs,
                vec!["93.184.216.34:443".parse::<SocketAddr>().unwrap()]
            );
        }
        other => panic!("expected a direct route, got {other:?}"),
    }
    assert!(
        build_remote_client(
            &route_remote(href, PROXIED).unwrap(),
            Duration::from_secs(5),
            PROXIED
        )
        .is_ok()
    );
}

#[test]
fn a_system_proxy_never_opens_local_or_plain_http_urls() {
    // 3. Literal local addresses and local names, 4. plain HTTP.
    for href in [
        "https://127.0.0.1/x.png",
        "https://localhost/x.png",
        "https://10.0.0.5/x.png",
        "https://192.168.1.2/x.png",
        "https://[::1]/x.png",
        "https://printer.local/x.png",
        "http://img.shields.io/x.png",
    ] {
        assert_eq!(
            route_remote(href, PROXIED).unwrap_err().as_ref(),
            "Blocked URL",
            "{href}"
        );
    }
    // Control: the same proxy carries a public HTTPS name.
    assert!(route_remote("https://img.shields.io/x.png", PROXIED).is_ok());
}

#[test]
fn remote_redirects_follow_the_same_routing_rule() {
    let origin = url::Url::parse("https://img.example/a.png").unwrap();
    let url = |href: &str| url::Url::parse(href).unwrap();
    // 5. A redirect to a literal private address or a local name is
    // stopped whether or not a proxy carries the request.
    for next in [
        "https://127.0.0.1/x.png",
        "https://10.0.0.1/x.png",
        "https://[::1]/x.png",
        "https://localhost/x.png",
        "http://cdn.example/x.png",
    ] {
        assert!(
            !remote_redirect_allowed(&origin, &url(next), PROXIED),
            "{next}"
        );
        assert!(
            !remote_redirect_allowed(&origin, &url(next), DIRECT),
            "{next}"
        );
    }
    // Controls: the same host always; another host through the proxy;
    // directly only when every answer is public.
    assert!(remote_redirect_allowed(
        &origin,
        &url("https://img.example/b.png"),
        DIRECT
    ));
    assert!(remote_redirect_allowed(
        &origin,
        &url("https://cdn.example/x.png"),
        PROXIED
    ));
    assert!(!remote_redirect_allowed(
        &origin,
        &url("https://cdn.example/x.png"),
        DIRECT
    ));
    let public = Network {
        proxy_for: no_proxy,
        resolve: public_dns,
    };
    assert!(remote_redirect_allowed(
        &origin,
        &url("https://cdn.example/x.png"),
        public
    ));
}

#[test]
fn one_private_dns_answer_fails_the_whole_resolution() {
    // `fails closed when DNS returns any non-public endpoint`.
    let url = url::Url::parse("https://embed.example/").unwrap();
    let resolve = |addrs: &[&str]| {
        pinned_endpoint(
            url.clone(),
            "embed.example".into(),
            addrs.iter().map(|a| a.parse().unwrap()).collect(),
        )
    };
    assert!(resolve(&["93.184.216.34:443"]).is_ok());
    assert!(resolve(&["93.184.216.34:443", "10.0.0.1:443"]).is_err());
    assert!(resolve(&["[::1]:443"]).is_err());
    assert!(resolve(&[]).is_err());
    // Loopback aliases and IPv4-mapped IPv6 never reach DNS.
    for href in [
        "https://localhost./",
        "https://LOCALHOST/",
        "https://[::ffff:127.0.0.1]/",
    ] {
        assert!(allowed_https_url(href).is_none(), "{href}");
    }
}

#[test]
fn redirect_and_url_policy_rejects_private_and_local_targets() {
    let origin = url::Url::parse("https://example.com/embed/1").unwrap();
    let same_origin = url::Url::parse("https://example.com/embed/2").unwrap();
    let loopback = url::Url::parse("https://127.0.0.1/admin").unwrap();
    let private = url::Url::parse("https://192.168.1.1/").unwrap();
    let downgrade = url::Url::parse("http://example.com/embed/2").unwrap();
    let other_host = url::Url::parse("https://other.example/embed/2").unwrap();

    assert!(redirect_allowed(&origin, &same_origin, true));
    assert!(!redirect_allowed(&origin, &loopback, false));
    assert!(!redirect_allowed(&origin, &private, false));
    assert!(!redirect_allowed(&origin, &downgrade, false));
    assert!(!redirect_allowed(&origin, &other_host, true));
}

#[test]
fn private_and_local_targets_never_load() {
    use super::super::url::allowed_https_href;
    assert!(allowed_https_href("https://example.com/a").is_some());
    for href in [
        "https://localhost/",
        "https://printer.local/",
        "https://router.home.arpa/",
        "https://127.0.0.1/",
        "https://10.1.2.3/",
        "https://192.168.1.1/",
        "https://[::1]/",
        "https://[::ffff:127.0.0.1]/",
        "https://user:pw@example.com/",
        "http://example.com/",
    ] {
        assert!(allowed_https_href(href).is_none(), "{href}");
    }
    assert!(is_public_ip("8.8.8.8".parse().unwrap()));
    assert!(!is_public_ip("100.64.0.1".parse().unwrap()));
    assert!(!is_public_ip("169.254.1.1".parse().unwrap()));
    assert!(!is_public_ip("224.0.0.1".parse().unwrap()));
    assert!(is_public_ip("2606:4700::1111".parse().unwrap()));
    assert!(!is_public_ip("2001:db8::1".parse().unwrap()));
    assert!(!is_public_ip("fe80::1".parse().unwrap()));
    assert!(!is_public_ip("2002::1".parse().unwrap()));
}
