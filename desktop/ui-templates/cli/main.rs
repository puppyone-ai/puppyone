//! Trusted static exporter and isolated worker entry point for portable views.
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
    if path.extension().is_some_and(|ext| ext == "json") && !bytes.ends_with(b"\n") {
        file.write_all(b"\n")?;
    }
    file.persist(path)?;
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if po_ui_templates::live::worker_requested() {
        po_ui_templates::live::worker_main()
    }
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

type ExportError = Box<dyn std::error::Error>;
type Assets = std::collections::BTreeMap<(&'static str, String), Vec<u8>>;

fn render_bundle(
    id: &str,
    files: &mut Assets,
) -> Result<po_ui_templates::bundle::Bundle, ExportError> {
    use po_ui_templates::{bundle::Bundle, surface::Region};
    let mut bundle = Bundle {
        schema_version: 2,
        theme: THEME
            .map(po_ui_templates::theme::Snapshot::capture)
            .transpose()
            .map_err(|e| format!("theme.rs: {e}"))?,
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
    install_activity(&mut bundle).map_err(|e| format!("chat/activity.rs: {e}"))?;
    for area in bundle.image_areas() {
        let folder = Path::new(env!("SIDEBAR_AUTHOR_DIR")).join(area);
        let variant = folder.join(if po_ui_templates::is_dark() {
            "wallpaper.dark.jpg"
        } else {
            "wallpaper.light.jpg"
        });
        let is_portrait = area == po_ui_templates::bundle::PORTRAIT_AREA;
        let path = if is_portrait {
            Path::new(env!("SIDEBAR_AUTHOR_DIR"))
                .join(bundle.portrait_path().ok_or("missing portrait path")?)
        } else if variant.try_exists()? {
            variant
        } else {
            folder.join(package::WALLPAPER)
        };
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > po_ui_templates::bundle::asset_limit(area) as u64 {
            return Err("expected a bounded regular image".into());
        }
        let bytes = fs::read(&path)?;
        if is_portrait {
            package::decode_portrait(&bytes)?;
        } else {
            package::decode_wallpaper(&bytes)?;
        }
        let digest = blake3::hash(&bytes).to_hex().to_string();
        bundle.images.insert(area.into(), digest.clone());
        files.entry((area, digest)).or_insert(bytes);
        if files.values().map(Vec::len).sum::<usize>() > po_ui_templates::bundle::IMAGE_LIMIT {
            return Err("package artwork exceeds 2 MiB".into());
        }
    }
    Ok(bundle)
}

fn export_bundle(dir: &Path, id: &str) -> Result<(), ExportError> {
    use po_ui_templates::{
        bundle::{Adaptive, Bundle, image_name},
        for_appearance,
    };
    let mut files = Assets::new();
    let mut light = for_appearance(false, || render_bundle(id, &mut files))?;
    let mut dark = for_appearance(true, || render_bundle(id, &mut files))?;
    // Keep the user's selected variant when a layout uses the unchanged
    // reference palette. Never discard an override in just one mode.
    if !light.templates.is_empty()
        && ((light.theme == Some(Default::default()) && dark.theme == light.theme)
            || (light.theme.as_ref().is_some_and(|t| t.is_neutral(false))
                && dark.theme.as_ref().is_some_and(|t| t.is_neutral(true))))
    {
        light.theme = None;
        dark.theme = None;
    }
    let (layouts, panels) = (light.templates.len(), light.panels.len());
    let adaptive = light.portrait_path().is_some()
        || light != dark
        || env::args_os().skip(2).any(|a| a == "--adaptive");
    let bytes = if adaptive {
        let pair = Adaptive {
            schema_version: 3,
            id: id.into(),
            light,
            dark,
        };
        let mut data = serde_json::to_vec(&pair)?;
        data.push(b'\n');
        Adaptive::parse(&data, id)?;
        data
    } else {
        let mut data = serde_json::to_vec_pretty(&light)?;
        data.push(b'\n');
        Bundle::parse(&data, id)?;
        data
    };
    fs::create_dir_all(dir)?;
    for ((area, digest), data) in files {
        let parent = dir.join(area);
        fs::create_dir_all(&parent)?;
        let name = if adaptive {
            image_name(area, &digest)?
        } else {
            package::WALLPAPER.to_string()
        };
        publish(&parent.join(name), &data)?;
    }
    publish(&dir.join("manifest.json"), &bytes)?;
    println!(
        "Exported {layouts} layouts and {panels} panels to {}",
        dir.display()
    );
    Ok(())
}
