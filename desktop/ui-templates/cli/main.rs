//! Author tool for trusted local source only. The installation directory contains data only.
use po_ui_templates::{
    package::{self, Manifest, decode},
    sidebar::Sidebar,
};
use std::{env, fs, io::Write, path::Path};
type SourceSurface = (
    &'static str,
    &'static str,
    fn() -> po_ui_templates::surface::Widget,
);
type SourceView = (&'static str, fn() -> Sidebar);
include!(concat!(env!("OUT_DIR"), "/views.rs"));

fn publish(path: &Path, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("missing parent")?)?;
    file.write_all(bytes)?;
    if path.extension().is_some_and(|ext| ext == "json") {
        file.write_all(b"\n")?;
    }
    file.persist(path)?;
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .ok_or("usage: puppyone-template <output-directory>/<package-id>")?;
    let id = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid package path")?;
    if MULTI {
        return export_bundle(&dir, id);
    }
    let manifest = serde_json::to_vec_pretty(&Manifest {
        id: id.into(),
        schema_version: 1,
        target: "agent_sidebar".into(),
        views: VIEWS.iter().map(|(id, _)| id.to_string()).collect(),
    })?;
    Manifest::parse(&manifest, id)?;
    let mut output = Vec::new();
    let mut wallpaper = None;
    for (name, make) in VIEWS {
        let view = make().export().map_err(|e| format!("{name}.rs: {e}"))?;
        if view.has_wallpaper() && wallpaper.is_none() {
            let path = Path::new(env!("SIDEBAR_AUTHOR_DIR")).join(package::WALLPAPER);
            if !path.symlink_metadata()?.is_file()
                || path.metadata()?.len() > package::MAX_WALLPAPER_BYTES as u64
            {
                return Err("expected a regular wallpaper.jpg up to 1 MiB".into());
            }
            let bytes = fs::read(path)?;
            package::decode_wallpaper(&bytes)?;
            wallpaper = Some(bytes);
        }
        let bytes = serde_json::to_vec_pretty(&view)?;
        decode(&bytes, None)?;
        output.push((name, bytes));
    }
    let views = dir.join("agent_sidebar");
    fs::create_dir_all(&views)?;
    if let Some(bytes) = wallpaper {
        publish(&views.join(package::WALLPAPER), &bytes)?;
    }
    for (name, bytes) in output {
        publish(&views.join(format!("{name}.json")), &bytes)?;
    }
    publish(&dir.join("manifest.json"), &manifest)?;
    println!("Exported {} views to {}", VIEWS.len(), dir.display());
    Ok(())
}

fn export_bundle(dir: &std::path::Path, id: &str) -> Result<(), Box<dyn std::error::Error>> {
    use po_ui_templates::{bundle::Bundle, surface::Region};
    let mut bundle = Bundle {
        schema_version: 2,
        id: id.into(),
        ..Bundle::default()
    };
    for (name, make) in VIEWS {
        bundle.sidebar.insert(name.to_string(), make().export()?);
    }
    for &(area, name, make) in SURFACES {
        let region = Region::from_source(area, name)?;
        let layout = make()
            .export(region)
            .map_err(|e| format!("{area}/{name}.rs: {e}"))?;
        if region == Region::Panel {
            bundle.panels.insert(name.to_string(), layout);
        } else if bundle.templates.insert(region, layout).is_some() {
            return Err(format!(
                "duplicate template for {region:?} at {area}/{name}.rs, keep only one source"
            )
            .into());
        }
    }
    let mut files = Vec::new();
    let mut total = 0;
    for area in bundle.image_areas() {
        let path = std::path::PathBuf::from(env!("SIDEBAR_AUTHOR_DIR"))
            .join(area)
            .join(package::WALLPAPER);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > package::MAX_WALLPAPER_BYTES as u64 {
            return Err("expected a bounded regular JPEG".into());
        }
        let bytes = fs::read(&path)?;
        package::decode_wallpaper(&bytes)?;
        bundle
            .images
            .insert(area.into(), blake3::hash(&bytes).to_hex().to_string());
        total += bytes.len();
        if total > po_ui_templates::bundle::IMAGE_LIMIT {
            return Err("package artwork exceeds 2 MiB".into());
        }
        files.push((area, bytes));
    }
    let mut bytes = serde_json::to_vec_pretty(&bundle)?;
    bytes.push(b'\n');
    Bundle::parse(&bytes, id)?;
    fs::create_dir_all(dir)?;
    for (area, data) in files {
        let parent = dir.join(area);
        fs::create_dir_all(&parent)?;
        publish(&parent.join(package::WALLPAPER), &data)?;
    }
    publish(&dir.join("manifest.json"), &bytes[..bytes.len() - 1])?;
    println!(
        "Exported {} layouts and {} panels to {}",
        bundle.templates.len(),
        bundle.panels.len(),
        dir.display()
    );
    Ok(())
}
