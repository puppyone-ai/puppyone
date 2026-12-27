use super::*;
use po_client::cloud_access::model_connections::drivers::metadata_client;

fn list(connection: &ModelConnection, key: Option<&str>) -> Result<Vec<CatalogModel>, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async { list_models(&metadata_client()?, connection, key).await })
}

/// `providerDrivers.test.mjs`: "supports an explicit model ID when
/// /models is absent, without inventing capabilities".
#[test]
fn a_manual_model_is_served_when_the_service_lists_none() {
    let (port, server) = serve("404 Not Found", "{}");
    let connection = ModelConnection {
        endpoint: format!("http://127.0.0.1:{port}/proxy/v1"),
        manual_model_id: Some("manual".into()),
        manual_context_window: Some(4096),
        ..Default::default()
    };
    let models = list(&connection, None).unwrap();
    server.join().unwrap();
    assert_eq!(
        models,
        [CatalogModel {
            context: Some(4096),
            ..CatalogModel::named("manual".into())
        }]
    );
    // Without a manual model a missing catalog is an error.
    let (port, server) = serve("404 Not Found", "{}");
    let bare = ModelConnection {
        endpoint: format!("http://127.0.0.1:{port}/v1"),
        ..Default::default()
    };
    assert_eq!(list(&bare, None).unwrap_err(), "ENDPOINT_NOT_FOUND");
    server.join().unwrap();
}

/// One HTTP exchange on a loopback port: the request head, answered
/// with `status` and `body`.
fn serve(status: &'static str, body: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let n = stream.read(&mut request).unwrap();
        let head = String::from_utf8_lossy(&request[..n]).to_string();
        write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        head
    });
    (port, server)
}

#[test]
fn generic_services_are_read_over_http() {
    let (port, server) = serve("200 OK", r#"{"data":[{"id":"local-model"}]}"#);
    let connection = ModelConnection {
        endpoint: format!("http://127.0.0.1:{port}/v1"),
        ..Default::default()
    };
    let models = list(&connection, Some("sk-test")).unwrap();
    let head = server.join().unwrap();
    assert!(head.starts_with("GET /v1/models "), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer sk-test")
    );
    assert_eq!(
        models.into_iter().map(|m| m.id).collect::<Vec<_>>(),
        ["local-model"]
    );
}

/// `rejects metadata that echoes a credential`, `does not follow a
/// metadata redirect with credentials`.
#[test]
fn a_catalog_echoing_the_key_or_redirecting_is_refused() {
    let connection = |port: u16| ModelConnection {
        endpoint: format!("http://127.0.0.1:{port}/v1"),
        ..Default::default()
    };
    let (port, server) = serve("200 OK", r#"{"data":[{"id":"synthetic-private-key"}]}"#);
    assert_eq!(
        list(&connection(port), Some("synthetic-private-key")),
        Err("INVALID_RESPONSE".into())
    );
    server.join().unwrap();
    // The redirect's target is never contacted.
    let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let elsewhere = target.local_addr().unwrap().port();
    let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = origin.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = origin.accept().unwrap();
        let mut request = [0u8; 2048];
        let _ = stream.read(&mut request).unwrap();
        write!(
                stream,
                "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:{elsewhere}/v1/models\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            )
            .unwrap();
    });
    assert_eq!(
        list(&connection(port), Some("synthetic-private-key")),
        Err("REDIRECT_REJECTED".into())
    );
    server.join().unwrap();
    assert_eq!(
        target.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
