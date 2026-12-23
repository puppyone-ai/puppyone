//! Compile the native registry and bundle editable examples and preview images.
use flate2::{Compression, write::GzEncoder};
use std::{env, fs, io, path::Path};
use tar::Builder;

#[path = "style_archive.rs"]
mod archive;
use archive::collect;

pub fn pack() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build/template_kit.rs");
    println!("cargo:rerun-if-changed=build/style_archive.rs");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Explicit allowlist. The product registry must not depend on a legacy
    // package manifest or pick up local drafts.
    let names = [
        "board", "celadon", "default", "headline", "matinee", "metro", "paper", "phosphor",
        "poster", "receipt", "soda", "studio", "wall",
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
        let source = Path::new("styles").join(id);
        println!("cargo:rerun-if-changed={}", root.join(&source).display());
        collect(&mut sources, &root, &source)?;
        for name in ["preview-light.jpg", "preview-dark.jpg"] {
            let path = Path::new(id).join(name);
            if presets.join(&path).is_file() {
                println!("cargo:rerun-if-changed={}", presets.join(&path).display());
                collect(&mut previews, &presets, &path)?;
            }
        }
    }
    sources.into_inner()?.finish()?;
    previews.into_inner()?.finish()?;
    let mut modules = String::new();
    let mut list = String::new();
    let mut regions = String::new();
    for name in &names {
        let dir = root.join("styles").join(name).canonicalize()?;
        let src = super::style_source::generate(&dir, name).map_err(io::Error::other)?;
        let key = format!("preset_{}", name.replace('-', "_"));
        modules.push_str(&format!(
            "#[allow(dead_code,unused_imports)] mod {key} {{ {src} }}\n"
        ));
        list.push_str(&format!("{key}::style(),"));
        regions.push_str(&format!("{name:?}=>{key}::regions,"));
    }
    modules.push_str(&format!(
        "fn definitions()->Vec<po_ui_templates::native::GroupedStyle>{{vec![{list}]}}\n\
         fn preset_regions(id:&str)->RegionBuilder{{match id {{{regions} _=>|r|r}}}}"
    ));
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("native_styles.rs"),
        modules,
    )?;
    println!(
        "cargo:rustc-env=PUPPYONE_BUNDLED_STYLES={}",
        names.join(",")
    );
    Ok(())
}
