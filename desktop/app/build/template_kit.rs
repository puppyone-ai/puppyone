//! One compressed author workspace for every desktop distribution. No runtime
//! checkout, symlinks, host compiler paths or files from the user's project.
use flate2::{Compression, write::GzEncoder};
use std::{env, fs, io, path::Path};
use tar::{Builder, Header};

pub fn pack() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Explicit allowlist. The product registry must not depend on a legacy
    // package manifest or pick up local drafts.
    let names = [
        "board", "celadon", "default", "headline", "metro", "paper", "phosphor", "poster",
        "receipt", "soda", "studio", "wall",
    ];
    let presets = root.join("assets/ui-templates/presets");
    let out = env::var_os("OUT_DIR").unwrap();
    let mut sources = Builder::new(GzEncoder::new(
        fs::File::create(Path::new(&out).join("reference-styles.tar.gz"))?,
        Compression::fast(),
    ));
    let mut previews = Builder::new(GzEncoder::new(
        fs::File::create(Path::new(&out).join("previews.tar.gz"))?,
        Compression::fast(),
    ));
    for id in &names {
        collect(&mut sources, &root, &Path::new("styles").join(id))?;
        for name in ["preview-light.jpg", "preview-dark.jpg"] {
            let path = Path::new(id).join(name);
            if presets.join(&path).is_file() {
                collect(&mut previews, &presets, &path)?;
            }
        }
    }
    sources.into_inner()?.finish()?;
    previews.into_inner()?.finish()?;
    let mut modules = String::new();
    let mut list = String::new();
    for name in &names {
        let dir = root.join("styles").join(name).canonicalize()?;
        let src = super::style_source::generate(&dir, name).map_err(io::Error::other)?;
        let key = format!("preset_{}", name.replace('-', "_"));
        modules.push_str(&format!(
            "#[allow(dead_code,unused_imports)] mod {key} {{ {src} }}\n"
        ));
        list.push_str(&format!("{key}::style(),"));
    }
    modules.push_str(&format!(
        "fn definitions()->Vec<po_ui_templates::native::Style>{{vec![{list}]}}"
    ));
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("native_styles.rs"),
        modules,
    )?;
    println!(
        "cargo:rustc-env=PUPPYONE_BUNDLED_STYLES={}",
        names.join(",")
    );
    // These two archives are included only by the regression fixtures.
    println!("cargo:rerun-if-changed={}", presets.display());
    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("style-presets.tar.gz");
    let mut packages = Builder::new(GzEncoder::new(fs::File::create(out)?, Compression::fast()));
    collect(&mut packages, &presets, Path::new(""))?;
    packages.into_inner()?.finish()?;
    let file =
        fs::File::create(Path::new(&env::var_os("OUT_DIR").unwrap()).join("template-kit.tar.gz"))?;
    let mut archive = Builder::new(GzEncoder::new(file, Compression::fast()));
    println!("cargo:rerun-if-changed=build/template_kit.rs");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    let workspace = fs::read_to_string(root.join("Cargo.toml"))?;
    let versions = workspace
        .split_once("[workspace.package]")
        .unwrap()
        .1
        .split('[')
        .next()
        .unwrap();
    let mut toml = format!(
        "[workspace]\nmembers = [\"desktop/puppyone-ui\", \"desktop/ui-templates\", \"core/theme\"]\nresolver = \"3\"\n[workspace.package]{versions}\n[profile.dev]\ndebug = 0\n\n[patch.crates-io]\n"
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
        "core/theme/Cargo.toml",
        "core/theme/src",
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
        println!("cargo:rerun-if-changed=../../{name}");
        collect(&mut archive, &root, Path::new(name))?;
    }
    // Only ship sources with a distribution package. Local drafts and
    // unrelated files in the checkout must not enter the SDK archive.
    for name in &names {
        let source = Path::new("styles").join(name);
        println!("cargo:rerun-if-changed=../../{}", source.display());
        collect(&mut archive, &root, &source)?;
    }
    archive.into_inner()?.finish()?;
    Ok(())
}

type Archive = Builder<GzEncoder<fs::File>>;
fn collect(archive: &mut Archive, root: &Path, path: &Path) -> io::Result<()> {
    let source = root.join(path);
    let meta = source.symlink_metadata()?;
    if meta.is_dir() {
        let mut names = fs::read_dir(source)?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        for name in names {
            if name.to_string_lossy().starts_with('.') || name == "target" {
                continue;
            }
            collect(archive, root, &path.join(name))?;
        }
    } else if meta.is_file() {
        add(archive, path, &fs::read(source)?)?;
    }
    Ok(())
}

fn add(archive: &mut Archive, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    archive.append_data(&mut header, path, bytes)
}
