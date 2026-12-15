use super::*;
use crate::platform::templates::package::fixtures::{ID, RELEASE};

/// `downloads without forwarding the session token`: the network the
/// store uses sends no credential and follows no redirect.
#[test]
fn store_requests_carry_no_credentials_and_follow_no_redirects() {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for stream in listener.incoming().take(2) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push(line.trim_end().to_ascii_lowercase());
            }
            stream
                    .write_all(b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                    .unwrap();
            requests.push(head);
        }
        requests
    });
    let post = Http
        .post_json(
            &format!("{origin}/api/templates/{ID}/download"),
            &json!({ "release_id": RELEASE }),
            Duration::from_secs(10),
            JSON_MAX,
        )
        .unwrap();
    let get = Http
        .get(
            &format!("{origin}/api/templates/{ID}/package"),
            Duration::from_secs(10),
            JSON_MAX,
        )
        .unwrap();
    assert_eq!((post.0, get.0), (302, 302));
    let requests = server.join().unwrap();
    assert!(requests[0][0].starts_with("post /api/templates/"));
    assert!(requests[1][0].starts_with("get /api/templates/"));
    for head in &requests {
        assert!(
            !head
                .iter()
                .any(|h| h.starts_with("authorization:") || h.starts_with("cookie:")),
            "{head:?}"
        );
        assert!(!head.iter().any(|h| h.contains("/elsewhere")));
    }
}
