//! Distribution data. Nothing from the author workspace is run here.
#[cfg(test)]
use super::{Catalog, load};
use std::{collections::BTreeMap, io::Read};

pub(super) fn previews() -> Result<super::distribution::Files, String> {
    unpack(include_bytes!(concat!(env!("OUT_DIR"), "/previews.tar.gz")))
}

#[cfg(test)]
pub(super) fn files() -> Result<super::distribution::Files, String> {
    unpack(&super::legacy::PACKAGES)
}

fn unpack(bytes: &[u8]) -> Result<super::distribution::Files, String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut files = BTreeMap::new();
    for file in archive.entries().map_err(|e| e.to_string())? {
        let mut file = file.map_err(|e| e.to_string())?;
        let path = file.path().map_err(|e| e.to_string())?.into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        files.insert(path, bytes);
    }
    Ok(files)
}

#[cfg(test)]
pub(super) fn catalog() -> Result<Catalog, String> {
    let files = files()?;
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

// Only byte-identical, already verified shipped modules skip worker startup.
// The module is always hashed and checked against the manifest first.
#[cfg(test)]
pub(super) fn preflighted(digest: &str) -> bool {
    static DIGESTS: std::sync::LazyLock<std::collections::BTreeSet<String>> =
        std::sync::LazyLock::new(|| {
            files()
                .unwrap_or_default()
                .into_iter()
                .filter(|(path, _)| path.extension().is_some_and(|e| e == "wasm"))
                .map(|(_, bytes)| blake3::hash(&bytes).to_hex().to_string())
                .collect()
        });
    DIGESTS.contains(digest)
}
