//! Provenance verification for the shipped WebView bundles: every bundle
//! receipt under `assets/web/*.json` must match the live `web-ui/`, `shared/`,
//! `locales/`, and `tools/` sources in this repository as well as the
//! committed bundle outputs.
use core::prelude::v1::test;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const WEB_BUNDLES: &[&str] = &[
    "app-preview",
    "excalidraw",
    "html-visual",
    "office-viewer",
    "render-service",
    "structured-viewers",
];

fn crate_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> &'static Path {
    crate_root()
        .parent()
        .expect("puppy-one-rust lives inside the repository root")
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|_| panic!("missing {}", path.display()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn resolve_source(key: &str) -> PathBuf {
    if let Some(local) = key.strip_prefix("native/") {
        crate_root().join(local)
    } else {
        repo_root().join(key)
    }
}

#[test]
fn bundles_ship_the_verified_web_ui_sources() {
    for bundle in WEB_BUNDLES {
        let receipt_path = crate_root().join(format!("assets/web/{bundle}.json"));
        let receipt: Value = serde_json::from_slice(&read(&receipt_path)).unwrap();

        let entry = receipt["entry"]
            .as_str()
            .unwrap_or_else(|| panic!("{bundle}: missing entry"));
        let entry_hash = receipt["entryHash"]
            .as_str()
            .unwrap_or_else(|| panic!("{bundle}: missing entryHash"));
        assert_eq!(
            sha256_hex(&read(&crate_root().join(entry))),
            entry_hash,
            "{bundle}: entry {entry} drifted from receipt"
        );

        let sources = receipt["sourceHashes"]
            .as_object()
            .unwrap_or_else(|| panic!("{bundle}: missing sourceHashes"));
        assert!(
            !sources.is_empty(),
            "{bundle}: sourceHashes must not be empty"
        );
        for (module, expected_hash) in sources {
            let actual = sha256_hex(&read(&resolve_source(module)));
            assert_eq!(
                Some(actual.as_str()),
                expected_hash.as_str(),
                "{bundle}: source {module} drifted from receipt (rerun node tools/import-{bundle}.mjs)"
            );
        }

        // The pack-installed whiteboard is verified by the viewer packs.
        if *bundle == "excalidraw" {
            continue;
        }
        let outputs = receipt["outputs"]
            .as_object()
            .unwrap_or_else(|| panic!("{bundle}: missing outputs"));
        assert!(!outputs.is_empty(), "{bundle}: outputs must not be empty");
        for (output, expected_hash) in outputs {
            let actual = sha256_hex(&read(&crate_root().join(format!("assets/web/{output}"))));
            assert_eq!(
                Some(actual.as_str()),
                expected_hash.as_str(),
                "{bundle}: output {output} drifted from receipt"
            );
        }
    }
}
