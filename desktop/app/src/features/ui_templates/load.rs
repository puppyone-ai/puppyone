//! File work stays off the UI thread. Each package is read through directory
//! handles, with a bounded number of views and bytes. Ignore all other assets.
use super::{Artwork, Catalog, SidebarView, Views, builtin, watch::Revision};
use cap_std::{ambient_authority, fs::Dir};
use po_ui_templates::package::{self, MAX_BYTES, Manifest};
use std::{collections::BTreeMap, io::Read, path::Path, sync::Arc};

const MAX_PACKAGES: usize = 32;

pub(super) fn root_dir(path: &Path) -> Result<Dir, String> {
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("template root must be a directory".into());
    }
    Dir::open_ambient_dir(path, ambient_authority()).map_err(|e| e.to_string())
}
fn directory(parent: &Dir, name: &str) -> Result<Dir, String> {
    if !parent.symlink_metadata(name).is_ok_and(|m| m.is_dir()) {
        return Err(format!("expected a regular directory: {name}"));
    }
    parent.open_dir(name).map_err(|e| e.to_string())
}
fn read(parent: &Dir, name: &str, limit: usize) -> Result<Vec<u8>, String> {
    let meta = parent
        .symlink_metadata(name)
        .map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(format!("invalid or oversized file: {name}"));
    }
    let mut bytes = Vec::new();
    parent
        .open(name)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err(format!("oversized file: {name}"));
    }
    Ok(bytes)
}

fn artwork(
    dir: &Dir,
    previous: Option<&Arc<Artwork>>,
    hash: Option<&str>,
) -> Result<Arc<Artwork>, String> {
    let bytes = read(dir, package::WALLPAPER, package::MAX_WALLPAPER_BYTES)?;
    if hash.is_some_and(|h| blake3::hash(&bytes).to_hex().as_str() != h) {
        return Err("wallpaper checksum mismatch".into());
    }
    if let Some(old) = previous
        && old.bytes == bytes
    {
        return Ok(old.clone());
    }
    let mut pixels =
        package::decode_wallpaper(&bytes).map_err(|e| format!("wallpaper.jpg: {e}"))?;
    // GPUI uses BGRA. This conversion and all JPEG work run on the loader thread.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let image = crate::ui::media::render_image_from_bgra(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
        0,
    )
    .ok_or("invalid wallpaper pixels")?;
    Ok(Arc::new(Artwork { bytes, image }))
}

fn load_package(
    root: &Dir,
    id: &str,
    revision: &mut Revision,
    old: &Catalog,
) -> Result<(Views, Option<super::skin::Installed>), String> {
    revision.track(root, id);
    let dir = directory(root, id)?;
    revision.track(root, format!("{id}/manifest.json"));
    let previous = old.packages.get(id);
    let data = read(&dir, "manifest.json", po_ui_templates::bundle::LIMIT)?;
    #[derive(serde::Deserialize)]
    struct Version {
        schema_version: u8,
    }
    if serde_json::from_slice::<Version>(&data)
        .map_err(|e| e.to_string())?
        .schema_version
        == 2
    {
        let manifest = po_ui_templates::bundle::Bundle::parse(&data, id)?;
        let mut skin = super::Skin {
            layouts: super::official().layouts.clone(),
            panels: manifest.panels,
            ..Default::default()
        };
        let themed = !manifest.templates.is_empty();
        skin.layouts.extend(manifest.templates);
        let mut total = 0;
        for (area, digest) in manifest.images {
            // Only paths returned by Bundle::image_areas reach here. Validate
            // and watch each parent too, including context_drawer/<page>.
            let mut path = std::path::PathBuf::from(id);
            let mut folder = dir.try_clone().map_err(|e| e.to_string())?;
            for part in area.split('/') {
                path.push(part);
                revision.track(root, &path);
                folder = directory(&folder, part)?;
            }
            revision.track(root, path.join(package::WALLPAPER));
            let previous = old.bundles.get(id).and_then(|b| b.skin.art.get(&area));
            let asset = artwork(&folder, previous, Some(&digest))?;
            total += asset.bytes.len();
            if total > po_ui_templates::bundle::IMAGE_LIMIT {
                return Err("package artwork exceeds 2 MiB".into());
            }
            skin.art.insert(area, asset);
        }
        let views = manifest
            .sidebar
            .into_iter()
            .map(|(name, spec)| {
                let artwork = skin
                    .art
                    .get("agent_sidebar")
                    .filter(|_| spec.has_wallpaper())
                    .cloned();
                (name, Arc::new(SidebarView { spec, artwork }))
            })
            .collect();
        return Ok((
            views,
            Some(super::skin::Installed {
                themed,
                skin: Arc::new(skin),
            }),
        ));
    }
    let manifest = Manifest::parse(&data, id)?;
    revision.track(root, format!("{id}/agent_sidebar"));
    let sidebar = directory(&dir, "agent_sidebar")?;
    let mut views = BTreeMap::new();
    let mut cover = None;
    for name in manifest.views {
        let file = format!("{name}.json");
        revision.track(root, format!("{id}/agent_sidebar/{file}"));
        let data = read(&sidebar, &file, MAX_BYTES)?;
        let spec = package::decode(&data, builtin(&name).map(|v| &v.spec))
            .map_err(|e| format!("{file}: {e}"))?;
        let artwork = if spec.has_wallpaper() {
            if cover.is_none() {
                revision.track(root, format!("{id}/agent_sidebar/{}", package::WALLPAPER));
                cover = Some(artwork(
                    &sidebar,
                    previous.and_then(|views| views.values().find_map(|v| v.artwork.as_ref())),
                    None,
                )?);
            }
            cover.clone()
        } else {
            None
        };
        views.insert(name, Arc::new(SidebarView { spec, artwork }));
    }
    Ok((views, None))
}

/// A failed edit retains exactly that package's last good version. Missing
/// package directories are removals and must never retain the old selection.
pub(super) fn scan(root: &Dir, old: &Catalog, revision: &mut Revision) -> Result<Catalog, String> {
    revision.track(root, "");
    let mut catalog = Catalog::default();
    let mut count = 0;
    for (i, entry) in root.entries().map_err(|e| e.to_string())?.enumerate() {
        if i >= MAX_PACKAGES * 4 {
            return Err("too many entries in template root".into());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !package::valid_id(&id) || id == "official" {
            continue;
        }
        count += 1;
        if count > MAX_PACKAGES {
            return Err("too many template directories".into());
        }
        match load_package(root, &id, revision, old) {
            Ok((views, bundle)) => {
                if let Some(bundle) = bundle {
                    catalog.bundles.insert(id.clone(), bundle);
                }
                if !views.is_empty() {
                    catalog.packages.insert(id, views);
                }
            }
            Err(error) => {
                catalog.errors.insert(id.clone(), format!("{id}: {error}"));
                if let Some(bundle) = old.bundles.get(&id) {
                    catalog.bundles.insert(id.clone(), bundle.clone());
                }
                if let Some(views) = old.packages.get(&id) {
                    catalog.packages.insert(id, views.clone());
                }
            }
        }
    }
    Ok(catalog)
}
