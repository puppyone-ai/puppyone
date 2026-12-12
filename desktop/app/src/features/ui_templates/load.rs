//! File work stays off the UI thread. Each package is read through directory
//! handles, with a bounded number of views and bytes. Ignore all other assets.
use super::{Catalog, builtin, watch::Revision};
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
fn read(parent: &Dir, name: &str) -> Result<Vec<u8>, String> {
    let meta = parent
        .symlink_metadata(name)
        .map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(format!("invalid or oversized file: {name}"));
    }
    let mut bytes = Vec::new();
    parent
        .open(name)
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn load_package(root: &Dir, id: &str, revision: &mut Revision) -> Result<super::Views, String> {
    revision.track(root, id);
    let dir = directory(root, id)?;
    revision.track(root, format!("{id}/manifest.json"));
    let manifest = Manifest::parse(&read(&dir, "manifest.json")?, id)?;
    revision.track(root, format!("{id}/agent_sidebar"));
    let sidebar = directory(&dir, "agent_sidebar")?;
    let mut views = BTreeMap::new();
    for name in manifest.views {
        let file = format!("{name}.json");
        revision.track(root, format!("{id}/agent_sidebar/{file}"));
        let data = read(&sidebar, &file)?;
        let view = package::decode(&data, builtin(&name).map(Arc::as_ref))
            .map_err(|e| format!("{file}: {e}"))?;
        views.insert(name, Arc::new(view));
    }
    Ok(views)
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
        match load_package(root, &id, revision) {
            Ok(views) => {
                catalog.packages.insert(id, views);
            }
            Err(error) => {
                catalog.errors.insert(id.clone(), format!("{id}: {error}"));
                if let Some(views) = old.packages.get(&id) {
                    catalog.packages.insert(id, views.clone());
                }
            }
        }
    }
    Ok(catalog)
}
