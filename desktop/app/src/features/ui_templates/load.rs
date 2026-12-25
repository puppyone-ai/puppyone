//! File work stays off the UI thread. Each package is read through directory
//! handles, with a bounded number of views and bytes. Ignore all other assets.
use super::{Artwork, Catalog, SidebarView, Views};
#[cfg(test)]
use super::{builtin, watch::Revision};
use cap_std::{ambient_authority, fs::Dir};
use po_ui_templates::bundle::{Bundle, IMAGE_LIMIT, PORTRAIT_AREA, image_name};
use po_ui_templates::package;
#[cfg(test)]
use po_ui_templates::{
    bundle::{Adaptive, asset_limit},
    live::{self, Package},
    package::{MAX_BYTES, Manifest},
};
#[cfg(test)]
use std::io::Read;
use std::{collections::BTreeMap, path::Path, sync::Arc};

// Preserve room for the previous 32 local installations after seeding.
#[cfg(test)]
const MAX_PACKAGES: usize = 48;

pub(super) fn root_dir(path: &Path) -> Result<Dir, String> {
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("template root must be a directory".into());
    }
    Dir::open_ambient_dir(path, ambient_authority()).map_err(|e| e.to_string())
}
#[cfg(test)]
fn directory(parent: &Dir, name: &str) -> Result<Dir, String> {
    if !parent.symlink_metadata(name).is_ok_and(|m| m.is_dir()) {
        return Err(format!("expected a regular directory: {name}"));
    }
    parent.open_dir(name).map_err(|e| e.to_string())
}
#[cfg(test)]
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

#[cfg(test)]
fn artwork(
    dir: &Dir,
    previous: Option<&Arc<Artwork>>,
    hash: Option<&str>,
) -> Result<Arc<Artwork>, String> {
    let bytes = read(dir, package::WALLPAPER, package::MAX_WALLPAPER_BYTES)?;
    decode_art(bytes, previous, hash)
}
pub(super) fn decode_art(
    bytes: Vec<u8>,
    previous: Option<&Arc<Artwork>>,
    hash: Option<&str>,
) -> Result<Arc<Artwork>, String> {
    decode_image(bytes, previous, hash, false)
}
fn decode_image(
    bytes: Vec<u8>,
    previous: Option<&Arc<Artwork>>,
    hash: Option<&str>,
    portrait: bool,
) -> Result<Arc<Artwork>, String> {
    if hash.is_some_and(|h| blake3::hash(&bytes).to_hex().as_str() != h) {
        return Err("wallpaper checksum mismatch".into());
    }
    if let Some(old) = previous
        && old.bytes == bytes
    {
        return Ok(old.clone());
    }
    let mut pixels = if portrait {
        package::decode_portrait(&bytes)?
    } else {
        package::decode_wallpaper(&bytes).map_err(|e| format!("wallpaper.jpg: {e}"))?
    };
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

#[cfg(test)]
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
    let data = read(&dir, "manifest.json", live::MAX_MANIFEST)?;
    #[derive(serde::Deserialize)]
    struct Version {
        schema_version: u8,
    }
    let version = serde_json::from_slice::<Version>(&data)
        .map_err(|e| e.to_string())?
        .schema_version;
    if (2..=4).contains(&version) {
        return load_bundle(id, &data, version, old, true, |area, name| {
            let mut path = std::path::PathBuf::from(id);
            let mut folder = dir.try_clone().map_err(|e| e.to_string())?;
            for part in area.split('/').filter(|p| !p.is_empty()) {
                path.push(part);
                revision.track(root, &path);
                folder = directory(&folder, part)?;
            }
            revision.track(root, path.join(name));
            read(
                &folder,
                name,
                if area.is_empty() {
                    live::MAX_MODULE
                } else {
                    asset_limit(area)
                },
            )
        });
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
        // Only the historical v1 decoder has an ungrouped header by default.
        let mut base = builtin(&name).map(|v| v.spec.clone());
        if name == "computer_grid"
            && id != "default"
            && let Some(b) = &mut base
        {
            b.machine_header = Some(Default::default());
        }
        let spec = package::decode(&data, base.as_ref()).map_err(|e| format!("{file}: {e}"))?;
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
#[cfg(test)]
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

/// Decode legacy regression fixtures before entering the native resolver.
#[cfg(test)]
pub(super) fn load_bundle(
    id: &str,
    data: &[u8],
    version: u8,
    old: &Catalog,
    preflight: bool,
    mut asset: impl FnMut(&str, &str) -> Result<Vec<u8>, String>,
) -> Result<(Views, Option<super::skin::Installed>), String> {
    let mut program = None;
    let (light, dark) = if version == 4 {
        let p = Package::parse(data, id)?;
        let bytes = asset("", &p.module_name())?;
        p.verify(&bytes)?;
        let previous = old
            .bundles
            .get(id)
            .and_then(|b| b.skin.program.as_ref())
            .filter(|it| it.digest == p.digest);
        program = Some(if let Some(previous) = previous {
            previous.clone()
        } else {
            if preflight && !super::presets::preflighted(&p.digest) {
                for dark in [false, true] {
                    let input = po_ui_templates::ui::Input {
                        dark,
                        ..Default::default()
                    };
                    live::evaluate(super::scene::worker()?, &bytes, &input)?;
                }
            }
            Arc::new(super::Program {
                digest: p.digest,
                module: bytes,
            })
        });
        (p.base.light, Some(p.base.dark))
    } else if version == 3 {
        let pair = Adaptive::parse(data, id)?;
        (pair.light, Some(pair.dark))
    } else {
        (Bundle::parse(data, id)?, None)
    };
    let (views, mut installed) = resolve(id, light, dark, None, old, |area, file| {
        if version < 3 && !area.is_empty() {
            asset(area, package::WALLPAPER)
        } else {
            asset(area, file)
        }
    })?;
    installed.manifest = Some(blake3::hash(data));
    if let Some(program) = program {
        installed.themed = true;
        Arc::make_mut(&mut installed.skin).program = Some(program.clone());
        if let Some((_, skin)) = &mut installed.dark {
            Arc::make_mut(skin).program = Some(program);
        }
    }
    Ok((views, Some(installed)))
}

/// Resolve Rust views and their assets. Package formats stay in the test adapter.
pub(super) fn resolve(
    id: &str,
    light: Bundle,
    dark: Option<Bundle>,
    native: Option<super::native::Functions>,
    old: &Catalog,
    mut asset: impl FnMut(&str, &str) -> Result<Vec<u8>, String>,
) -> Result<(Views, super::skin::Installed), String> {
    // A theme, its layouts and both sets of assets succeed or fail together.
    let family = if let Some(theme) = &light.theme {
        let night = dark
            .as_ref()
            .and_then(|b| b.theme.as_ref())
            .unwrap_or(theme);
        Some(po_theme::Family {
            id: crate::features::sub_theme_catalog::style_id(id),
            name: id.into(),
            author: None,
            themes: vec![theme.entry(false)?, night.entry(true)?],
        })
    } else {
        None
    };
    let themed = super::native::is_developer_id(id)
        || native.is_some()
        || family.is_some()
        || !light.templates.is_empty()
        || !light.panels.is_empty();
    let old = old.bundles.get(id);
    let mut total = 0;
    let mut assets = BTreeMap::new();
    let mut resolve = |manifest: Bundle,
                       night: bool,
                       preview_name: &str,
                       previous: Option<&Arc<super::Skin>>|
     -> Result<_, String> {
        let reference = super::skin::reference(night);
        let mut skin = super::Skin {
            dark: night,
            native,
            activity: manifest
                .activity
                .map(Arc::new)
                .or_else(|| reference.activity.clone()),
            visuals: reference.visuals.clone(),
            layouts: reference.layouts.clone(),
            panels: manifest.panels,
            ..Default::default()
        };
        for (region, layout) in manifest.templates {
            skin.set_layout_from(&reference, region, layout)?;
        }
        for (area, digest) in manifest.images {
            let key = (area.clone(), digest.clone());
            if let Some(shared) = assets.get(&key) {
                skin.art.insert(area, Arc::clone(shared));
                continue;
            }
            let name = image_name(&area, &digest)?;
            let bytes = asset(&area, &name)?;
            total += bytes.len();
            if total > IMAGE_LIMIT {
                return Err("package artwork exceeds 2 MiB".into());
            }
            let asset = decode_image(
                bytes,
                previous.and_then(|s| s.art.get(&area)),
                Some(&digest),
                area == PORTRAIT_AREA,
            )?;
            assets.insert(key, asset.clone());
            skin.art.insert(area, asset);
        }
        skin.preview = asset("", preview_name)
            .ok()
            .or_else(|| asset("", "preview.jpg").ok())
            .and_then(|bytes| {
                decode_art(bytes, previous.and_then(|s| s.preview.as_ref()), None).ok()
            });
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
            .collect::<Views>();
        Ok((views, Arc::new(skin)))
    };
    let (views, skin) = resolve(light, false, "preview-light.jpg", old.map(|b| &b.skin))?;
    let dark = dark
        .map(|b| {
            resolve(
                b,
                true,
                "preview-dark.jpg",
                old.and_then(|p| p.dark.as_ref().map(|(_, s)| s)),
            )
        })
        .transpose()?;
    Ok((
        views,
        super::skin::Installed {
            #[cfg(test)]
            manifest: None,
            themed,
            family,
            skin,
            dark,
        },
    ))
}
