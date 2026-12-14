use super::*;
use core::prelude::v1::test;

/// The product's own example pack (`tests/fixtures/extensions/viewer-packs/glb/manifest.json`).
fn glb() -> Value {
    serde_json::json!({
        "schemaVersion": 1,
        "id": "ai.puppyone.viewer.glb",
        "publisher": "puppyone",
        "version": "1.0.0",
        "engines": { "puppyone": ">=0.1.2 <1.0.0", "viewerApi": "1" },
        "activationEvents": ["onFileExtension:.glb"],
        "viewer": { "entry": "viewer.html", "source": "range-resource", "sources": ["local"], "runtime": [] },
        "formats": [{
            "id": "glb", "label": "glTF Binary Scene", "extensions": [".glb"],
            "mimeTypes": ["model/gltf-binary"], "category": "binary",
            "defaultViewer": "plugin:ai.puppyone.viewer.glb", "editable": false
        }],
        "permissions": { "currentDocument": ["metadata", "readRange"], "relatedFiles": "none", "network": [] }
    })
}

#[test]
fn the_product_example_pack_is_valid_and_host_bound() {
    let manifest = validate(&glb()).unwrap();
    assert_eq!(manifest.viewer.entry, "viewer.html");
    assert_eq!(manifest.formats[0].extensions, vec![".glb"]);
    assert!(compatible(&manifest, "0.5.0").is_ok());
    assert_eq!(
        compatible(&manifest, "1.0.0"),
        Err("host-version-incompatible")
    );
    assert_eq!(
        compatible(&manifest, "0.1.1"),
        Err("host-version-incompatible")
    );
}

#[test]
fn manifests_overreaching_api_v1_are_refused() {
    let refused = |edit: fn(&mut Value), code: &str| {
        let mut raw = glb();
        edit(&mut raw);
        let errors = validate(&raw).unwrap_err();
        assert!(errors.iter().any(|e| e == code), "{code}: {errors:?}");
    };
    refused(
        |m| m["permissions"]["network"] = serde_json::json!(["https://x.test"]),
        "permissions.network-must-be-empty-v1",
    );
    refused(
        |m| m["permissions"]["relatedFiles"] = "same-directory".into(),
        "permissions.relatedFiles-must-be-none-v1",
    );
    refused(
        |m| m["viewer"]["entry"] = "../escape.html".into(),
        "viewer.entry-traversal-or-control",
    );
    refused(
        |m| m["viewer"]["entry"] = "/abs.html".into(),
        "viewer.entry-absolute-or-empty-segment",
    );
    refused(
        |m| m["viewer"]["sources"] = serde_json::json!(["local", "cloud"]),
        "viewer.sources-must-be-local-only",
    );
    refused(
        |m| m["formats"][0]["defaultViewer"] = "plugin:other.pack".into(),
        "formats[0].defaultViewer-must-match-plugin-id",
    );
    refused(
        |m| m["formats"][0]["editable"] = true.into(),
        "formats[0].editable-must-be-false",
    );
    refused(
        |m| m["activationEvents"] = serde_json::json!(["onStartup"]),
        "activationEvents-startup-forbidden",
    );
    refused(
        |m| m["activationEvents"] = serde_json::json!(["onFileExtension:.gltf"]),
        "activationEvents-must-match-formats",
    );
    refused(|m| m["id"] = "single".into(), "id-invalid");
    refused(|m| m["version"] = "v1.0.0".into(), "version-invalid");
    refused(|m| m["surprise"] = true.into(), "manifest-unknown-keys");
}

#[test]
fn npm_ranges_evaluate_like_the_product() {
    let ok = |range: &str, v: &str| {
        host_range(range)
            .unwrap()
            .iter()
            .any(|r| r.matches(&semver::Version::parse(v).unwrap()))
    };
    assert!(ok("^1.2.0", "1.9.0") && !ok("^1.2.0", "2.0.0"));
    assert!(ok("1.x || 3.x", "3.1.0") && !ok("1.x || 3.x", "2.0.0"));
    assert!(ok("1.0.0 - 2.0.0", "2.0.0") && !ok("1.0.0 - 2.0.0", "2.0.1"));
    assert!(ok(">= 0.1.0 < 0.2.0", "0.1.5"));
    assert!(host_range("not a range").is_none());
    assert_eq!(
        normalize_relative_path("dist\\viewer.html").unwrap(),
        "dist/viewer.html"
    );
}
