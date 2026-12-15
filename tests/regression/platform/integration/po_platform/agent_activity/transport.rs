use super::*;
use core::prelude::v1::test;
#[test]
fn tokens_belong_to_one_session_and_provider() {
    let mut auth = Auth::default();
    let token = auth.issue("t1", "codex");
    assert!(token.len() >= 43);
    assert!(auth.verify("t1", "codex", &token));
    assert!(!auth.verify("t1", "claude", &token));
    assert!(!auth.verify("t2", "codex", &token));
    assert!(!auth.verify("t1", "codex", &format!("{token}x")));
    let shell = auth.issue("t2", "*");
    assert!(auth.verify("t2", "claude", &shell));
    // Re-issuing replaces the old token; revoking ends it.
    let again = auth.issue("t1", "codex");
    assert!(!auth.verify("t1", "codex", &token));
    assert!(auth.verify("t1", "codex", &again));
    assert!(auth.revoke("t1"));
    assert!(!auth.verify("t1", "codex", &again));
    auth.ttl = Duration::ZERO;
    let expired = auth.issue("t3", "pi");
    assert!(!auth.verify("t3", "pi", &expired));
}
#[test]
fn long_runtime_directories_use_a_short_private_socket_path() {
    let short = endpoint(Path::new("/tmp/x"));
    assert_eq!(short, PathBuf::from("/tmp/x/activity.sock"));
    let long = endpoint(&Path::new("/").join("a".repeat(120)));
    assert!(long.as_os_str().len() < 104);
    assert!(long.to_string_lossy().contains("puppyone-aa-"));
}
#[cfg(unix)]
#[test]
fn the_socket_accepts_one_verified_frame_per_connection() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("rt/activity.sock");
    let received = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = received.clone();
    let server = Server::start(
        socket.clone(),
        Arc::new(|e: &Envelope| e.token == "t".repeat(40)),
        Arc::new(move |e| {
            sink.lock().unwrap().push(e);
            true
        }),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let envelope = |token: String| Envelope {
        terminal_session_id: "t1".into(),
        provider_id: "codex".into(),
        token,
        payload: Projected {
            event_name: "PreToolUse".into(),
            session_id: None,
            turn_id: None,
            tool_call_id: "c".into(),
            tool_name: "Read".into(),
            cwd: "/".into(),
            input: Default::default(),
        },
    };
    for token in ["t".repeat(40), "u".repeat(40)] {
        let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        stream
            .write_all(envelope(token).to_frame().as_bytes())
            .unwrap();
    }
    let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
    stream.write_all(b"not json\n").unwrap();
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(5);
    while received.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(*received.lock().unwrap(), [envelope("t".repeat(40))]);
    drop(server);
    assert!(!socket.exists());
}

#[cfg(not(unix))]
#[test]
fn loopback_endpoint_accepts_one_verified_frame_per_connection() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("rt/activity.sock");
    let received = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = received.clone();
    let server = Server::start(
        socket.clone(),
        Arc::new(|e: &Envelope| e.token == "t".repeat(40)),
        Arc::new(move |e| {
            sink.lock().unwrap().push(e);
            true
        }),
    )
    .unwrap();
    let port: u16 = std::fs::read_to_string(&socket)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(port > 0);
    let envelope = |token: String| Envelope {
        terminal_session_id: "t1".into(),
        provider_id: "codex".into(),
        token,
        payload: Projected {
            event_name: "PreToolUse".into(),
            session_id: None,
            turn_id: None,
            tool_call_id: "c".into(),
            tool_name: "Read".into(),
            cwd: "C:\\repo".into(),
            input: Default::default(),
        },
    };
    for token in ["t".repeat(40), "u".repeat(40)] {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(envelope(token).to_frame().as_bytes())
            .unwrap();
    }
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(b"not json\n").unwrap();
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(5);
    while received.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(*received.lock().unwrap(), [envelope("t".repeat(40))]);
    drop(server);
    assert!(!socket.exists());
}
