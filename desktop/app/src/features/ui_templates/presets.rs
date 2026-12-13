//! Distribution data. Nothing from the author workspace is run here.
use super::{Catalog, load};
use std::{collections::BTreeMap, io::Read};
const PACKAGES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/style-presets.tar.gz"));

pub(super) fn catalog() -> Result<Catalog, String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(PACKAGES));
    let mut files = BTreeMap::new();
    for file in archive.entries().map_err(|e| e.to_string())? {
        let mut file = file.map_err(|e| e.to_string())?;
        let path = file.path().map_err(|e| e.to_string())?.into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        files.insert(path, bytes);
    }
    let mut result = Catalog::default();
    for (path, bytes) in &files {
        if path.file_name().and_then(|s| s.to_str()) != Some("manifest.json") {
            continue;
        }
        let dir = path.parent().ok_or("missing preset directory")?;
        let id = dir.to_str().ok_or("invalid preset directory")?;
        // Shipped modules were preflighted by the packer. Spawn no workers
        // while merely enumerating the appearance menu.
        #[derive(serde::Deserialize)]
        struct Header {
            schema_version: u8,
        }
        let version = serde_json::from_slice::<Header>(bytes)
            .map_err(|e| e.to_string())?
            .schema_version;
        let (views, bundle) =
            load::load_bundle(id, bytes, version, &result, false, |area, name| {
                files
                    .get(&dir.join(area).join(name))
                    .cloned()
                    .ok_or_else(|| format!("missing image for {id}"))
            })?;
        if let Some(bundle) = bundle {
            result.bundles.insert(id.into(), bundle);
        }
        if !views.is_empty() {
            result.packages.insert(id.into(), views);
        }
    }
    Ok(result)
}

/// A package installed by the user replaces an entire shipped look.
/// Never mix the two packages' layouts, palette or sidebar.
pub(super) fn add_missing(to: &mut Catalog, shipped: &Catalog) {
    for (id, bundle) in &shipped.bundles {
        if to.bundles.contains_key(id) || to.packages.contains_key(id) {
            continue;
        }
        to.bundles.insert(id.clone(), bundle.clone());
        if let Some(views) = shipped.packages.get(id) {
            to.packages.insert(id.clone(), views.clone());
        }
    }
}
