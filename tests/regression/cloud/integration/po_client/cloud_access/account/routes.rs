//! Local-only wire tests. The relay name cannot resolve: only the CONNECT
//! proxy knows how to reach the TLS endpoint behind it.
use po_transport::auth::{Error, Routes};
use std::time::Duration;
use tokio_tungstenite::tungstenite::{handshake, protocol::Role};
use url::Url;
use crate::{
    server_access::{
        protocol::Request,
        ssh::{Access, new_key, public_line},
    },
    cloud_access::gateway::AccessGateway,
};
use po_server_runtime::testing::{DEVICE, FOLDER, fake};
use futures_util::StreamExt;
use std::sync::Arc;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{self, pki_types::PrivatePkcs8KeyDer},
};

const LIMIT: Duration = Duration::from_secs(5);
const TUNNEL: &str = "wss://relay.invalid/api/v1/hosts/folders/test/tunnel";

async fn headers(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        assert!(bytes.len() < 8192);
        bytes.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(bytes).unwrap()
}

async fn proxy_request(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().await.unwrap();
    let connect = headers(&mut stream).await.to_ascii_lowercase();
    assert!(connect.starts_with("connect relay.invalid:443 http/1.1\r\n"));
    assert!(!connect.contains("/api/") && !connect.contains("synthetic"));
    assert!(!connect.contains("websocket") && !connect.contains("x-puppyone-"));
    stream
}

fn reply(request: &str, protocol: &str) -> String {
    let key = request
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("sec-websocket-key")
                .then(|| value.trim())
        })
        .unwrap();
    let accept = handshake::derive_accept_key(key.as_bytes());
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nConnection: keep-alive, Upgrade\r\nUpgrade: WebSocket\r\nSec-WebSocket-Accept: {accept}\r\n{protocol}\r\n"
    )
}

fn relay_tls() -> (TlsAcceptor, reqwest::Certificate) {
    let generated = rcgen::generate_simple_self_signed(vec!["relay.invalid".into()]).unwrap();
    let cert = generated.cert.der().clone();
    let root = reqwest::Certificate::from_der(&cert).unwrap();
    let key = PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert], key.into())
    .unwrap();
    (TlsAcceptor::from(Arc::new(config)), root)
}

#[tokio::test]
async fn direct_and_bypassed_wss_reach_the_origin_without_a_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let trap = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = reqwest::Proxy::https(format!("http://{}", trap.local_addr().unwrap()))
        .unwrap()
        .no_proxy(reqwest::NoProxy::from_string("relay.invalid"));
    let (tls, root) = relay_tls();
    let url = Url::parse(&format!("wss://relay.invalid:{}/connect", addr.port())).unwrap();
    for route in [None, Some(proxy)] {
        let routes = Routes::for_test(|b| {
            let b = b
                .resolve("relay.invalid", addr)
                .add_root_certificate(root.clone());
            match route {
                Some(p) => b.proxy(p),
                None => b.no_proxy(),
            }
        })
        .unwrap();
        let serve = async {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut stream = tls.accept(tcp).await.unwrap();
            let request = headers(&mut stream).await;
            assert!(request.starts_with("GET /connect HTTP/1.1"));
            stream
                .write_all(reply(&request, "").as_bytes())
                .await
                .unwrap();
        };
        let (result, ()) = timeout(LIMIT, async {
            tokio::join!(routes.websocket(&url, None, &[], LIMIT), serve)
        })
        .await
        .unwrap();
        result.unwrap();
    }
    assert!(
        timeout(Duration::from_millis(50), trap.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn https_and_wss_share_connect_dns_tls_and_keep_credentials_inside_the_tunnel() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy =
        reqwest::Proxy::https(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let (tls, root) = relay_tls();
    let routes = Routes::for_test(|b| b.proxy(proxy.clone()).add_root_certificate(root)).unwrap();
    let untrusted = Routes::for_test(|b| b.proxy(proxy)).unwrap();
    let server = tokio::spawn(async move {
        for step in 0..3 {
            let mut stream = proxy_request(&listener).await;
            stream
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            let accepted = tls.accept(stream).await;
            if step == 0 {
                assert!(
                    accepted.is_err(),
                    "the default client must still verify TLS"
                );
                continue;
            }
            let mut stream = accepted.unwrap();
            assert_eq!(stream.get_ref().1.server_name(), Some("relay.invalid"));
            let request = headers(&mut stream).await;
            if step == 1 {
                assert!(request.starts_with("GET /hosts HTTP/1.1"));
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                continue;
            }
            assert!(request.starts_with("GET /api/v1/hosts/folders/test/tunnel HTTP/1.1\r\n"));
            let lower = request.to_ascii_lowercase();
            assert!(
                lower.contains("sec-websocket-protocol: version.v1, version.bearer.synthetic\r\n")
            );
            assert!(lower.contains("x-puppyone-device-signature: synthetic-proof\r\n"));
            assert!(!lower.contains("proxy-authorization"));
            // One write: the first frame must survive the HTTP -> WS handoff.
            let mut bytes = reply(&request, "Sec-WebSocket-Protocol: version.v1\r\n").into_bytes();
            bytes.extend_from_slice(b"\x81\x10{\"type\":\"ready\"}");
            stream.write_all(&bytes).await.unwrap();
            return tokio_tungstenite::WebSocketStream::from_raw_socket(stream, Role::Server, None)
                .await;
        }
        unreachable!()
    });
    let url = Url::parse(TUNNEL).unwrap();
    assert!(matches!(
        untrusted.websocket(&url, None, &[], LIMIT).await,
        Err(Error::Unavailable)
    ));
    let http = Url::parse("https://relay.invalid/hosts").unwrap();
    assert!(
        routes
            .client(&http)
            .get(http)
            .timeout(LIMIT)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let mut socket = routes
        .websocket(
            &url,
            Some(("version.v1", "version.bearer.synthetic")),
            &[(
                "X-PuppyOne-Device-Signature".into(),
                "synthetic-proof".into(),
            )],
            LIMIT,
        )
        .await
        .unwrap();
    assert_eq!(
        timeout(LIMIT, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .to_text()
            .unwrap(),
        r#"{"type":"ready"}"#
    );
    let server = timeout(LIMIT, server).await.unwrap().unwrap();
    // Use the actual host key verifier, SSH user certificate and file channel,
    // not just an echo of a binary frame that resembles an SSH banner.
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let cloud = fake(root);
    let key = new_key();
    let issued = cloud.certificate(DEVICE, &public_line(&key)).unwrap();
    let stream = cloud.ssh_stream(Box::new(socket), Box::new(server));
    timeout(LIMIT, async {
        let access = Access::connect(
            stream,
            FOLDER,
            key,
            issued["certificate"].as_str().unwrap(),
            issued["host_key"].as_str().unwrap(),
        )
        .await
        .unwrap();
        let files = access.files().await.unwrap();
        let result = files
            .request(&Request::Read {
                path: "note.md".into(),
            })
            .await
            .unwrap();
        assert_eq!(result["content_base64"], "aGVsbG8=");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn proxy_refusal_never_redials_direct_and_loopback_never_reaches_the_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let trap = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = trap.local_addr().unwrap();
    let proxy = reqwest::Proxy::all(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let routes = Routes::for_test(|b| b.resolve("relay.invalid", addr).proxy(proxy)).unwrap();
    let proxy = tokio::spawn(async move {
        let mut stream = proxy_request(&listener).await;
        stream
            .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
        listener
    });
    assert!(matches!(
        routes
            .websocket(&TUNNEL.parse().unwrap(), None, &[], LIMIT)
            .await,
        Err(Error::Unavailable)
    ));
    let listener = timeout(LIMIT, proxy).await.unwrap().unwrap();
    let url = Url::parse(&format!("ws://{addr}/device")).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = trap.accept().await.unwrap();
        let request = headers(&mut stream).await;
        assert!(request.starts_with("GET /device HTTP/1.1"));
        assert!(
            !request
                .to_ascii_lowercase()
                .contains("sec-websocket-protocol")
        );
        stream
            .write_all(reply(&request, "").as_bytes())
            .await
            .unwrap();
    });
    routes.websocket(&url, None, &[], LIMIT).await.unwrap();
    timeout(LIMIT, server).await.unwrap().unwrap();
    assert!(
        timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_stalled_proxy_connect_obeys_the_handshake_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy =
        reqwest::Proxy::https(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let routes = Routes::for_test(|b| b.proxy(proxy)).unwrap();
    let url = Url::parse(TUNNEL).unwrap();
    let dial = routes.websocket(&url, None, &[], Duration::from_millis(500));
    let (result, _stalled) = timeout(LIMIT, async {
        tokio::join!(dial, proxy_request(&listener))
    })
    .await
    .unwrap();
    assert_eq!(result.err(), Some(Error::Timeout));
}

#[tokio::test]
async fn disallowed_targets_and_header_overrides_fail_before_dialing() {
    let routes = Routes::new().unwrap();
    for target in [
        "ws://relay.invalid/tunnel",
        "https://relay.invalid/tunnel",
        "wss://user@relay.invalid/tunnel",
        "wss://relay.invalid/tunnel?ticket=synthetic",
        "wss://relay.invalid/tunnel#fragment",
    ] {
        let url = Url::parse(target).unwrap();
        assert_eq!(
            routes.websocket(&url, None, &[], LIMIT).await.err(),
            Some(Error::Configuration)
        );
    }
    let url = Url::parse(TUNNEL).unwrap();
    for name in ["Host", "Proxy-Authorization", "Sec-WebSocket-Protocol"] {
        let proof = [(name.to_owned(), "synthetic".to_owned())];
        assert_eq!(
            routes.websocket(&url, None, &proof, LIMIT).await.err(),
            Some(Error::Configuration)
        );
    }
}

#[tokio::test]
async fn upgrade_rejects_redirects_untrusted_protocols_and_incomplete_handshakes() {
    let routes = Routes::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = Url::parse(&format!("ws://{addr}/screen")).unwrap();
    for choice in [
        "redirect",
        "missing",
        "echo",
        "duplicate",
        "extension",
        "key",
        "wrong",
        "valid",
    ] {
        let operation = routes.websocket(&url, Some(("screen.v1", "ticket.synthetic")), &[], LIMIT);
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = headers(&mut stream).await;
            assert!(request.starts_with("GET /screen HTTP/1.1"));
            let selected = "Sec-WebSocket-Protocol: screen.v1\r\n";
            let response = match choice {
                // This server handles one request per connection. The next case
                // must open a new socket even if the redirect's EOF arrives late.
                "redirect" => format!(
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/elsewhere\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                ),
                "missing" => reply(&request, ""),
                "echo" => reply(&request, "Sec-WebSocket-Protocol: ticket.synthetic\r\n"),
                "duplicate" => reply(&request, &selected.repeat(2)),
                "extension" => reply(
                    &request,
                    &format!("{selected}Sec-WebSocket-Extensions: permessage-deflate\r\n"),
                ),
                "key" => reply(&request, selected).replace("Accept: ", "Accept: bad"),
                "wrong" => reply(&request, "Sec-WebSocket-Protocol: screen.v2\r\n"),
                _ => reply(&request, selected),
            };
            stream.write_all(response.as_bytes()).await.unwrap();
        };
        let (result, ()) = timeout(LIMIT, async { tokio::join!(operation, serve) })
            .await
            .unwrap();
        assert_eq!(
            result.err(),
            (choice != "valid").then_some(Error::InvalidResponse),
            "{choice}"
        );
    }
}

#[tokio::test]
async fn refusals_preserve_denial_and_credential_status_without_remote_prose() {
    let routes = Routes::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("ws://{}/tunnel", listener.local_addr().unwrap())).unwrap();
    for (status, body, expected) in [
        (401, "untrusted".into(), Error::InvalidCredentials),
        (
            403,
            r#"{"detail":{"code":"device_revoked","message":"untrusted"}}"#.into(),
            Error::Response(403, Some("device_revoked"), Default::default()),
        ),
        (403, "x".repeat(65537), Error::Http(403)),
    ] {
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            headers(&mut stream).await;
            let _ = stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status} Denied\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        };
        let (result, ()) = timeout(LIMIT, async {
            tokio::join!(routes.websocket(&url, None, &[], LIMIT), serve)
        })
        .await
        .unwrap();
        assert_eq!(result.err(), Some(expected));
    }
}
