//! Only legacy package and exporter tests need the old archives.
//! Build them on demand from checked-in fixtures, never during an app build.
#[path = "../../../../../../desktop/app/build/style_archive.rs"]
mod archive;
use archive::{add, collect};
use flate2::{Compression, write::GzEncoder};
use std::{fs, io, path::Path, sync::LazyLock};
use tar::Builder;

pub(super) static PACKAGES: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui-templates/presets");
    let mut packages = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    collect(&mut packages, &root, Path::new("")).expect("read package fixtures");
    packages.into_inner().unwrap().finish().unwrap()
});

pub(super) static KIT: LazyLock<Vec<u8>> =
    LazyLock::new(|| kit().expect("assemble legacy export fixtures"));

fn kit() -> io::Result<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut archive = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let workspace = fs::read_to_string(root.join("Cargo.toml"))?;
    let versions = workspace
        .split_once("[workspace.package]")
        .unwrap()
        .1
        .split('[')
        .next()
        .unwrap();
    let mut toml = format!(
        "[workspace]\nmembers = [\"desktop/puppyone-ui\", \"desktop/ui-templates\", \"shared/rust/theme\"]\nresolver = \"3\"\n[workspace.package]{versions}\n[profile.dev]\ndebug = 0\n\n[patch.crates-io]\n"
    );
    for line in workspace
        .lines()
        .filter(|s| s.starts_with("gpui-") && s.contains("vendor/"))
    {
        toml.push_str(line);
        toml.push('\n');
    }
    add(&mut archive, Path::new("Cargo.toml"), toml.as_bytes())?;
    for name in [
        "Cargo.lock",
        "LICENSE",
        "assets/ui-templates/official",
        "shared/rust/theme/Cargo.toml",
        "shared/rust/theme/src",
        "desktop/puppyone-ui",
        "desktop/ui-templates/Cargo.toml",
        "desktop/ui-templates/build.rs",
        "desktop/ui-templates/src",
        "desktop/ui-templates/cli",
        "desktop/ui-templates/examples/ink",
        "desktop/ui-templates/examples/midnight/agent_sidebar",
        "desktop/ui-templates/examples/website",
        "vendor/gpui-base",
        "vendor/gpui-pre",
        "vendor/gpui-pre-scheduler",
    ] {
        collect(&mut archive, &root, Path::new(name))?;
    }
    // Use the production allowlist, never local drafts.
    for name in env!("PUPPYONE_BUNDLED_STYLES").split(',') {
        let source = Path::new("styles").join(name);
        collect(&mut archive, &root, &source)?;
    }
    archive.into_inner()?.finish()
}
