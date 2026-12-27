use super::*;

/// A well-formed SHA-512 integrity (of no bytes in particular).
const INTEGRITY: &str = "sha512-JuH7xI6IzMtpOGblBFQMN9kAWw9WHT5HV8qkg2ITNAjV/57NdLyGASQAfm01lNDl5tnRcP1DHnB+m+sVmQ4GCw==";

fn manifest(agents: &str) -> CliManifest {
    read_manifest(&format!(
        r#"{{"schemaVersion": 1, "updatedAt": "2026-12-08", "agents": {{{agents}}}}}"#
    ))
    .unwrap()
}

fn entry(package: &str, version: &str, binary: &str) -> String {
    format!(
        r#"{{"package": "{package}", "version": "{version}", "integrity": "{INTEGRITY}", "binary": "{binary}", "tier": 1}}"#
    )
}

fn layout() -> InstallLayout {
    InstallLayout {
        prefix: PathBuf::from("/home/node/.local"),
        staging: PathBuf::from("/tmp/stage"),
    }
}

/// The Cloud's manifest names products by its own ids (`copilot`); each
/// becomes one pinned pack step for the installed product it names, in
/// manifest order, and only the tarball is ever installed.
#[test]
fn the_manifest_becomes_one_pinned_step_per_installed_product() {
    let manifest = manifest(&format!(
        r#""claude": {}, "codex": {}, "copilot": {}"#,
        entry("@anthropic-ai/claude-code", "2.1.337", "claude"),
        entry("@openai/codex", "0.174.0", "codex"),
        entry("@github/copilot", "1.0.9-beta.2", "copilot"),
    ));
    let plan = plan(&manifest, &cloud_products(), |_| None, &layout());
    let products: Vec<(&str, &str, &str)> = plan
        .steps
        .iter()
        .map(|s| (s.manifest_id.as_str(), s.product.as_str(), s.version.as_str()))
        .collect();
    assert_eq!(
        products,
        [
            ("claude", "claude", "2.1.337"),
            ("codex", "codex", "0.174.0"),
            ("copilot", "github-copilot", "1.0.9-beta.2"),
        ]
    );
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    let codex = &plan.steps[1];
    assert_eq!(
        codex.pack,
        ["npm", "pack", "@openai/codex@0.174.0", "--pack-destination", "/tmp/stage", "--silent"]
    );
    assert_eq!(
        codex.install(&layout(), Path::new("/tmp/stage/openai-codex-0.174.0.tgz")),
        [
            "npm",
            "install",
            "--global",
            "--no-audit",
            "--no-fund",
            "--prefix",
            "/home/node/.local",
            "/tmp/stage/openai-codex-0.174.0.tgz",
        ]
    );
}

/// Unknown products, ranges, tags, missing integrity, path-like binaries
/// and versions already installed are left out, each with its reason.
#[test]
fn entries_the_server_cannot_or_need_not_install_are_skipped_with_a_reason() {
    let manifest = manifest(&format!(
        r#""aaa-unknown": {}, "claude": {}, "codex": {}, "copilot": {}, "cursor": {}, "hermes": {}"#,
        entry("@x/y", "1.0.0", "y"),
        entry("@anthropic-ai/claude-code", "^2.1.0", "claude"),
        r#"{"package": "@openai/codex", "version": "0.174.0", "integrity": "sha1-abc", "binary": "codex"}"#,
        entry("@github/copilot", "latest", "copilot"),
        entry("cursor-agent", "1.2.3", "../bin/cursor"),
        entry("hermes-agent", "0.4.0", "hermes"),
    ));
    let plan = plan(
        &manifest,
        &cloud_products(),
        |product| (product == "hermes").then(|| "0.4.0".to_string()),
        &layout(),
    );
    let skipped: Vec<(&str, &Skip)> = plan
        .skipped
        .iter()
        .map(|s| (s.manifest_id.as_str(), &s.reason))
        .collect();
    let cursor_is_cloud = cloud_products().iter().any(|p| p.matches_key("cursor"));
    let hermes_is_cloud = cloud_products().iter().any(|p| p.matches_key("hermes"));
    let mut expected: Vec<(&str, Skip)> = vec![
        ("aaa-unknown", Skip::UnknownProduct),
        ("claude", Skip::NotPinned(Some("^2.1.0".into()))),
        ("codex", Skip::NoIntegrity),
        ("copilot", Skip::NotPinned(Some("latest".into()))),
    ];
    expected.push((
        "cursor",
        if cursor_is_cloud { Skip::Incomplete } else { Skip::UnknownProduct },
    ));
    expected.push((
        "hermes",
        if hermes_is_cloud {
            Skip::Current("0.4.0".into())
        } else {
            Skip::UnknownProduct
        },
    ));
    let expected: Vec<(&str, &Skip)> = expected.iter().map(|(id, skip)| (*id, skip)).collect();
    assert_eq!(skipped, expected);
    assert!(plan.steps.is_empty());
}

/// A manifest from a newer Cloud schema, or not a manifest at all, is
/// refused before anything is planned.
#[test]
fn a_manifest_this_server_cannot_read_is_refused() {
    assert_eq!(
        read_manifest(r#"{"schemaVersion": 2, "agents": {}}"#),
        Err(StewardError::UnsupportedSchema(2))
    );
    assert!(matches!(
        read_manifest(r#"{"schemaVersion": 1}"#),
        Err(StewardError::Malformed(_))
    ));
}

/// The integrity check is SHA-512 over the tarball's bytes.
#[test]
fn integrity_is_the_sha512_of_the_tarball() {
    let bytes = b"tarball bytes";
    let integrity = format!(
        "sha512-{}",
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(bytes))
    );
    assert!(verify_integrity(bytes, &integrity));
    assert!(!verify_integrity(b"other bytes", &integrity));
    assert!(!verify_integrity(bytes, "sha256-abc"));
    assert!(!verify_integrity(bytes, INTEGRITY));
}
