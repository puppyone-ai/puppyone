use super::*;
use core::prelude::v1::test;

/// The contract is the pinned copy, and what this module encodes of it
/// agrees with it.
#[test]
fn the_server_protocol_is_the_pinned_contract() {
    use sha2::Digest;
    let digest: String = sha2::Sha256::digest(CONTRACT.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        digest,
        "02ff590fe12189c436b579a679263afe3805132e9c0795723c6474b69ae55aec"
    );
    let contract: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
    let limits = &contract["limits"];
    assert_eq!(limits["max_file_bytes"], MAX_FILE_BYTES);
    assert_eq!(
        limits["max_directory_entries"],
        MAX_DIRECTORY_ENTRIES as u64
    );
    assert_eq!(limits["max_path_characters"], MAX_PATH_CHARACTERS as u64);
    assert_eq!(limits["max_line_bytes"], MAX_LINE_BYTES as u64);
    assert_eq!(
        limits["max_requests_in_flight_per_channel"],
        MAX_REQUESTS_IN_FLIGHT as u64
    );
    assert_eq!(
        limits["max_watches_per_channel"],
        MAX_WATCHES_PER_CHANNEL as u64
    );
    assert_eq!(
        limits["max_tunnels_per_device"],
        MAX_TUNNELS_PER_DEVICE as u64
    );
    assert_eq!(
        limits["max_tunnel_chunk_bytes"],
        MAX_TUNNEL_CHUNK_BYTES as u64
    );
    assert_eq!(contract["protocol"]["supported"][0], PROTOCOL_VERSION);
    for (code, value) in contract["errors"].as_object().unwrap() {
        assert_eq!(status(code) as u64, value.as_u64().unwrap(), "{code}");
    }
    // The launcher list is the registered providers'; the composition
    // root's tests compare it with `transport.execution.launchers`.
    assert_eq!(
        contract["transport"]["execution"]["launchers"][0],
        SHELL_LAUNCHER
    );
}

#[test]
fn paths_stay_inside_the_folder() {
    assert_eq!(relative_path("", true), Ok(String::new()));
    assert_eq!(relative_path("", false), Err("invalid_path"));
    assert_eq!(relative_path("a//b/", false), Ok("a/b".into()));
    for bad in [
        "../x",
        "a/../b",
        "./a",
        "/abs",
        "a\\b",
        "a\0b",
        ".git/config",
        "a/.GIT",
    ] {
        assert_eq!(relative_path(bad, true), Err("invalid_path"), "{bad}");
    }
    let request: Request = serde_json::from_str(
        r#"{"action":"write","path":"a","content_base64":"","expected_revision":null}"#,
    )
    .unwrap();
    assert!(request.mutating());
    let missing: Request =
        serde_json::from_str(r#"{"action":"write","path":"a","content_base64":""}"#).unwrap();
    assert!(matches!(
        missing,
        Request::Write {
            expected_revision: None,
            ..
        }
    ));
    assert!(matches!(
        request,
        Request::Write {
            expected_revision: Some(None),
            ..
        }
    ));
}
