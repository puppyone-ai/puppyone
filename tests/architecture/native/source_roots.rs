//! Source roots shared by the native message and icon catalog checks.
use std::path::{Path, PathBuf};

pub fn native_source_roots() -> Vec<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("tests/config/testing-contract.toml").is_file())
        .expect("PuppyOne workspace");
    let mut roots = vec![
        repo.join("client/src"),
        repo.join("server/runtime/ports/src"),
        repo.join("server/modules/screen/stream/src"),
    ];
    for layer in [
        "agent",
        "desktop",
        "mobile",
        "server",
        "server/modules",
        "shared/rust",
    ] {
        for dir in std::fs::read_dir(repo.join(layer)).unwrap() {
            let package = dir.unwrap().path();
            if package.join("Cargo.toml").is_file() && package.join("src").is_dir() {
                roots.push(package.join("src"));
            }
        }
    }
    roots
}
