use super::*;
use core::prelude::v1::test;

#[test]
fn rg30_viewer_and_platform_modules_hold_no_duplicate_source_budget_constants() {
    // Every manifest viewer id resolves through viewer_budget.
    for def in &manifest().viewers {
        assert_eq!(
            viewer_budget(&def.id),
            def.resource_policy.max_source_bytes,
            "viewer_budget mismatch for {}",
            def.id
        );
    }
    let crate_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let viewers_dir = crate_root.join("src/file_bench/viewers");
    let mut files = vec![crate_root.join("../../shared/rust/platform/src/platform/database.rs")];
    fn collect_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read viewers dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                if path.file_name().and_then(|s| s.to_str()) == Some("tests") {
                    continue;
                }
                collect_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs")
                && !path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.ends_with("_tests.rs") || n == "tests.rs")
            {
                out.push(path);
            }
        }
    }
    collect_rs(&viewers_dir, &mut files);
    let forbidden_patterns = [
        "const BUDGET:",
        "const MAX_SOURCE_BYTES:",
        "25 * 1024 * 1024",
        "512 * 1024 * 1024",
        "2 * 1024 * 1024 * 1024",
        "8 * 1024 * 1024 * 1024",
    ];
    for path in files {
        let raw = std::fs::read_to_string(&path).expect("read source file");
        // Strip trailing #[cfg(test)] mod tests section.
        let prod = raw.split("#[cfg(test)]\nmod tests").next().unwrap_or(&raw);
        for pattern in forbidden_patterns {
            assert!(
                !prod.contains(pattern),
                "RG-30 violation: {} contains duplicate budget constant pattern `{pattern}`; read manifest via registry::viewer_budget instead",
                path.display()
            );
        }
    }
}
