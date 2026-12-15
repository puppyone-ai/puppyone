use super::*;
use crate::platform::build_identity::Channel;
use std::process::Command;

fn test_backend(staging: PathBuf, expected_publishers: Vec<String>) -> Backend {
    Backend {
        exe: std::env::current_exe().unwrap(),
        staging,
        expected_publishers,
        staged: None,
    }
}

#[test]
fn unsigned_payload_is_refused_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let payload = dir.path().join("puppyone-0.5.0-win-x64-setup.exe");
    std::fs::write(&payload, b"MZ-unsigned-installer").unwrap();
    let staging = dir.path().join("staging");
    let mut backend = test_backend(staging.clone(), vec!["PuppyOne".into()]);
    let err = backend.prepare(&payload, "0.5.0").unwrap_err();
    assert!(
        err.contains("not Authenticode signed") || err.contains("trust verification failed"),
        "{err}"
    );
    assert!(backend.staged.is_none());
    assert!(
        !staging.join("puppyone-update-0.5.0.exe").exists(),
        "rejected unsigned payload must be deleted from staging"
    );
}

fn find_trusted_third_party_signed_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in ["node.exe", "git.exe", "pwsh.exe", "dotnet.exe"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    candidates.push(candidate);
                }
            }
        }
    }
    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    for rel in [
        r"explorer.exe",
        r"System32\WindowsPowerShell\v1.0\powershell.exe",
        r"System32\msiexec.exe",
        r"System32\cmd.exe",
    ] {
        let candidate = system_root.join(rel);
        if candidate.is_file() {
            candidates.push(candidate);
        }
    }
    candidates.into_iter().find(|path| {
        matches!(
            verify_authenticode(path, &[]),
            Err(AuthenticodeError::WrongPublisher(names)) if !names.is_empty()
        )
    })
}

#[test]
fn wrong_publisher_payload_is_refused_and_deleted() {
    // Locate a validly Authenticode-signed third-party binary on this
    // Windows host (e.g. `node.exe`, `git.exe`, or `pwsh.exe`) so the test
    // exercises both WinVerifyTrust success and publisher-mismatch refusal.
    let signed_exe = find_trusted_third_party_signed_exe()
        .expect("expected an embedded Authenticode-signed third-party executable on host");
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    let mut backend = test_backend(staging.clone(), vec!["PuppyOne".into()]);
    let err = backend.prepare(&signed_exe, "0.5.0").unwrap_err();
    assert!(
        err.contains("does not match expected publisher"),
        "expected publisher mismatch refusal, got: {err}"
    );
    assert!(backend.staged.is_none());
    assert!(
        !staging.join("puppyone-update-0.5.0.exe").exists(),
        "rejected wrong-publisher payload must be deleted from staging"
    );
}

#[test]
fn zip_payload_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let zip_payload = dir.path().join("puppyone-0.5.0-win-x64.zip");
    std::fs::write(&zip_payload, b"PK\x03\x04").unwrap();
    let staging = dir.path().join("staging");
    let mut backend = test_backend(staging.clone(), vec!["PuppyOne".into()]);
    let err = backend.prepare(&zip_payload, "0.5.0").unwrap_err();
    assert!(
        err.contains("only signed .exe installers are accepted"),
        "{err}"
    );
    assert!(backend.staged.is_none());
    assert!(!staging.exists());
}

#[test]
fn helper_aborts_without_installing_and_preserves_payload_when_pid_does_not_exit() {
    let dir = tempfile::tempdir().unwrap();
    let payload = dir.path().join("puppyone-update-0.5.0.exe");
    std::fs::write(&payload, b"MZ-staged-installer").unwrap();
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            INSTALL_HELPER_SCRIPT,
        ])
        .env("PUPPYONE_UPDATE_PID", std::process::id().to_string())
        .env("PUPPYONE_UPDATE_PAYLOAD", &payload)
        .env("PUPPYONE_UPDATE_EXE", std::env::current_exe().unwrap())
        .env("PUPPYONE_UPDATE_RELAUNCH", "0")
        .env("PUPPYONE_UPDATE_MAX_WAIT_TICKS", "3")
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "helper must abort when target PID is still alive"
    );
    assert!(
        payload.is_file(),
        "aborted helper must keep the staged payload for the next quit"
    );
}

#[test]
fn unsigned_running_build_reports_disabled_reason() {
    let config = Configuration {
        channel: Channel::Stable,
        current_version: "0.4.5".into(),
        feed: Some(
            url::Url::parse("https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest")
                .unwrap(),
        ),
        update_channel: Some("stable"),
        force_dev: false,
    };
    let (backend, reason) = open_with(&config, true, vec!["PuppyOne".into()]);
    assert!(
        backend.is_none(),
        "unsigned test binary must not enable auto-update"
    );
    let reason = reason.expect("unsigned running build must explain why updates are disabled");
    assert!(
        reason.contains("not code signed") || reason.contains("release certificate"),
        "{reason}"
    );
}

#[test]
fn a_build_naming_no_publisher_keeps_updates_disabled() {
    assert!(parse_publishers(None).is_empty());
    assert!(parse_publishers(Some(" ; \n ")).is_empty());
    let config = Configuration {
        channel: Channel::Stable,
        current_version: "0.4.5".into(),
        feed: Some(
            url::Url::parse("https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest")
                .unwrap(),
        ),
        update_channel: Some("stable"),
        force_dev: false,
    };
    let (backend, reason) = open_with(&config, true, Vec::new());
    assert!(backend.is_none());
    assert!(
        reason
            .expect("a build without publishers must explain why updates are disabled")
            .contains("trusted release certificate")
    );
}

#[test]
fn publisher_rotation_accepts_both_old_and_new_names() {
    let parsed = parse_publishers(Some("PuppyOne Legacy; PuppyOne, Inc.\n"));
    assert_eq!(parsed, vec!["PuppyOne Legacy", "PuppyOne, Inc."]);
    assert_eq!(
        publisher_matches(&["puppyone, inc.".into()], &parsed).as_deref(),
        Some("puppyone, inc.")
    );
    let parsed = parse_publishers(Some("PuppyOne Legacy; PuppyOne Inc."));
    assert_eq!(
        publisher_matches(&["puppyone inc.".into()], &parsed).as_deref(),
        Some("puppyone inc.")
    );
    assert_eq!(publisher_matches(&["Evil Corp".into()], &parsed), None);
}
