use super::*;
use core::prelude::v1::test;

fn app() -> AppInfo {
    AppInfo {
        name: "PuppyOne".into(),
        version: "1.0.0".into(),
        channel: "dev".into(),
    }
}

/// The pinned contract, byte for byte, and these constants with it.
#[test]
fn the_protocol_is_the_pinned_contract() {
    use sha2::Digest;
    let contract = include_str!("../../../../../contracts/cli-control-protocol.mjs");
    let digest: String = sha2::Sha256::digest(contract.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(digest, CONTRACT_DIGEST);
    for needle in [
        format!("CLI_CONTROL_PROTOCOL = {PROTOCOL};"),
        format!("CLI_CONTROL_MIN_PROTOCOL = {MIN_PROTOCOL};"),
        format!("CLI_LAUNCH_ARGUMENT = \"{LAUNCH_ARGUMENT}\";"),
        "requestBytes: 64 * 1024,".into(),
        "requestTimeoutMs: 5_000,".into(),
        format!("maxPaths: {MAX_PATHS},"),
        "maxPathLength: 4_096,".into(),
        "launchWaitMs: 10_000,".into(),
        format!("protocol: \"{PLIST_PROTOCOL}\","),
        format!("userDataName: \"{PLIST_USER_DATA_NAME}\","),
        format!("openExtensions: \"{PLIST_OPEN_EXTENSIONS}\","),
        format!("openMaxBytes: \"{PLIST_OPEN_MAX_BYTES}\","),
    ] {
        assert!(contract.contains(&needle), "{needle}");
    }
    let listed = contract
        .split("CLI_CONTROL_ERROR_CODES = Object.freeze([")
        .nth(1)
        .and_then(|rest| rest.split("]);").next())
        .unwrap();
    let codes: Vec<&str> = listed
        .split(',')
        .map(|c| c.trim().trim_matches('"'))
        .filter(|c| !c.is_empty())
        .collect();
    assert_eq!(codes, ERROR_CODES);
}

#[test]
fn requests_are_checked_before_anything_opens() {
    let app = app();
    let code = |line: &str| parse(line, &app).unwrap_err()["error"]["code"].clone();
    assert_eq!(code("not json"), "BAD_REQUEST");
    assert_eq!(code(r#"{"type":"hello"}"#), "BAD_REQUEST");
    assert_eq!(
        code(r#"{"protocol":2,"type":"hello"}"#),
        "PROTOCOL_UNSUPPORTED"
    );
    assert_eq!(code(r#"{"protocol":1,"type":"list"}"#), "BAD_REQUEST");
    assert_eq!(
        code(r#"{"protocol":1,"type":"open","paths":[]}"#),
        "BAD_REQUEST"
    );
    assert_eq!(
        code(r#"{"protocol":1,"type":"open","paths":["relative"]}"#),
        "BAD_REQUEST"
    );
    assert_eq!(
        code(r#"{"protocol":1,"type":"open","paths":["/a"],"activate":"yes"}"#),
        "BAD_REQUEST"
    );
    let many = format!(
        r#"{{"protocol":1,"type":"open","paths":[{}]}}"#,
        vec!["\"/a\""; MAX_PATHS + 1].join(",")
    );
    assert_eq!(code(&many), "BAD_REQUEST");
    assert_eq!(
        parse(
            r#"{"protocol":1,"type":"open","paths":["/a","/b"],"activate":false}"#,
            &app
        ),
        Ok(Request::Open {
            paths: vec!["/a".into(), "/b".into()],
            activate: false
        })
    );
    assert_eq!(
        parse(r#"{"protocol":1,"type":"hello"}"#, &app),
        Ok(Request::Hello)
    );
    let answer = hello(&app, &[".md".into()], 1024);
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["open"]["extensions"][0], ".md");
    assert_eq!(answer["app"]["channel"], "dev");
}

#[test]
fn the_endpoint_falls_back_under_tmp_for_a_long_home() {
    assert_eq!(
        endpoint(
            Path::new("/Users/a/Library/Application Support/PuppyOne"),
            501
        ),
        PathBuf::from("/Users/a/Library/Application Support/PuppyOne/cli/control.sock")
    );
    let long = PathBuf::from(format!("/Users/{}/PuppyOne", "x".repeat(100)));
    let fallback = endpoint(&long, 501);
    assert!(fallback.starts_with("/tmp/puppyone-cli-501"));
    assert_eq!(fallback.extension().and_then(|e| e.to_str()), Some("sock"));
    assert_eq!(fallback.file_stem().unwrap().len(), 16);
}

/// A client that sends its line and stops sending still gets its
/// answer on the same connection.
#[cfg(unix)]
#[test]
fn a_half_closed_request_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cli/control.sock");
    let incoming = serve(&socket, app()).unwrap();
    std::thread::spawn(move || {
        while let Ok(Incoming { request, reply }) = incoming.recv_blocking() {
            let answer = match request {
                Ok(Request::Hello) => hello(&app(), &[], 1),
                Ok(Request::Open { paths, .. }) => opened(
                    &app(),
                    paths
                        .iter()
                        .map(|p| result(p, Err(("PATH_NOT_FOUND", format!("{p} does not exist.")))))
                        .collect(),
                ),
                Err(answer) => answer,
            };
            let _ = reply.send_blocking(answer);
        }
    });
    let mode = std::fs::metadata(&socket).unwrap().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let mut client = UnixStream::connect(&socket).unwrap();
    client
        .write_all(b"{\"protocol\":1,\"type\":\"open\",\"paths\":[\"/nowhere\"]}\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    let answer: Value = serde_json::from_str(answer.trim()).unwrap();
    assert_eq!(answer["results"][0]["status"], "rejected");
    assert_eq!(answer["results"][0]["error"]["code"], "PATH_NOT_FOUND");
}
