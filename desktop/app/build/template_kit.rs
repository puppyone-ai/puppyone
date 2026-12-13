//! One compressed author workspace for every desktop distribution. No runtime
//! checkout, symlinks, host compiler paths or files from the user's project.
use flate2::{Compression, write::GzEncoder};
use std::{env, fs, io, path::Path};
use tar::{Builder, Header};

pub fn pack() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // These are exporter outputs. The app only decodes data, even for our
    // own presets. The editable sources travel separately in the author kit.
    let presets = root.join("assets/ui-templates/presets");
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
        "desktop/ui-templates/examples/presets",
        "desktop/ui-templates/Cargo.toml",
        "desktop/ui-templates/build.rs",
        "desktop/ui-templates/src",
        "desktop/ui-templates/cli",
        "desktop/ui-templates/examples/official",
        "desktop/ui-templates/examples/ink",
        "desktop/ui-templates/examples/midnight/agent_sidebar",
        "vendor/gpui-base",
        "vendor/gpui-pre",
        "vendor/gpui-pre-scheduler",
    ] {
        println!("cargo:rerun-if-changed=../../{name}");
        collect(&mut archive, &root, Path::new(name))?;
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
