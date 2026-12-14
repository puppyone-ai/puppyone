use super::*;
use core::prelude::v1::test;

fn ok_result(stdout: &str) -> ProbeResult {
    ProbeResult {
        stdout: stdout.into(),
        stderr: String::new(),
        code: Some(0),
        signal: None,
    }
}

#[test]
fn caches_probe_result_by_canonical_path_mtime_and_size_and_persists_to_disk() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-cli");
    std::fs::write(&bin, b"#!/bin/sh\necho 1.0.0\n").unwrap();
    let cache_path = dir.path().join("probe-cache.json");
    let args = vec!["--version".to_string()];

    let mut cache = ExecutableFingerprintCache::new(Some(cache_path.clone()));
    assert!(cache.get(bin.to_str().unwrap(), &args).is_none());
    cache.insert(
        bin.to_str().unwrap(),
        &args,
        &ok_result("codex-cli 0.169.0\n"),
    );

    let hit = cache.get(bin.to_str().unwrap(), &args).unwrap();
    assert_eq!(hit.stdout, "codex-cli 0.169.0\n");
    assert_eq!(hit.code, Some(0));

    // Reload from disk simulates an application restart.
    let reloaded = ExecutableFingerprintCache::new(Some(cache_path));
    let persisted_hit = reloaded.get(bin.to_str().unwrap(), &args).unwrap();
    assert_eq!(persisted_hit.stdout, "codex-cli 0.169.0\n");
}

#[test]
fn invalidates_automatically_when_executable_contents_change() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-cli");
    std::fs::write(&bin, b"v1").unwrap();
    let args = vec!["--help".to_string()];

    let mut cache = ExecutableFingerprintCache::new(None);
    cache.insert(bin.to_str().unwrap(), &args, &ok_result("help v1"));
    assert!(cache.get(bin.to_str().unwrap(), &args).is_some());

    // Change file size to simulate an upgraded binary.
    std::fs::write(&bin, b"v2-upgraded-binary").unwrap();
    assert!(cache.get(bin.to_str().unwrap(), &args).is_none());
}

#[test]
fn never_caches_nonzero_or_auth_status_probes() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-cli");
    std::fs::write(&bin, b"bin").unwrap();
    let mut cache = ExecutableFingerprintCache::new(None);

    let version_args = vec!["--version".to_string()];
    cache.insert(
        bin.to_str().unwrap(),
        &version_args,
        &ProbeResult {
            stdout: String::new(),
            stderr: "boom".into(),
            code: Some(1),
            signal: None,
        },
    );
    assert!(cache.get(bin.to_str().unwrap(), &version_args).is_none());

    let auth_args = vec!["status".to_string()];
    assert!(!is_cacheable_static_probe(&auth_args));
    cache.insert(bin.to_str().unwrap(), &auth_args, &ok_result("signed in"));
    assert!(cache.get(bin.to_str().unwrap(), &auth_args).is_none());
}
