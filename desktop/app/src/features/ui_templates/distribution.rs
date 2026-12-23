//! Seed editable reference sources without modifying existing drafts.
//! Reading the catalog never compiles or executes the editable Rust.
#[cfg(test)]
use super::presets;
use std::io::Read;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

const KIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/reference-styles.tar.gz"));

pub(super) type Files = BTreeMap<PathBuf, Vec<u8>>;
#[derive(Default)]
#[cfg(test)]
struct Seed {
    source: Files,
    package: Files,
}

pub(super) fn valid(id: &str) -> bool {
    po_ui_templates::package::valid_id(id) && id != "official"
}

#[cfg(test)]
fn seeds() -> io::Result<BTreeMap<String, Seed>> {
    let mut all = BTreeMap::<String, Seed>::new();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(KIT));
    for entry in archive.entries()? {
        let mut file = entry?;
        let path = file.path()?.into_owned();
        let Ok(relative) = path.strip_prefix("styles") else {
            continue;
        };
        let Some((id, name)) = split(relative) else {
            continue;
        };
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        all.entry(id.into())
            .or_default()
            .source
            .insert(name.into(), data);
    }
    let mut packages = presets::files().map_err(io::Error::other)?;
    // The native fallback and the editable Default use the same export.
    // "official" remains a reserved recovery choice, never a user package.
    macro_rules! official {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui-templates/official/",
                $name
            ))
        };
    }
    let mut base: serde_json::Value = serde_json::from_slice(official!("workbench.json"))?;
    base["id"] = "default".into();
    let both = serde_json::json!({"schema_version":3,"id":"default","light":base,"dark":base});
    packages.insert("default/manifest.json".into(), serde_json::to_vec(&both)?);
    packages.insert(
        "default/preview-dark.jpg".into(),
        official!("preview-dark.jpg").to_vec(),
    );
    packages.insert(
        "default/preview-light.jpg".into(),
        official!("preview-light.jpg").to_vec(),
    );
    for (path, data) in packages {
        let Some((id, name)) = split(&path) else {
            continue;
        };
        all.entry(id.into())
            .or_default()
            .package
            .insert(name.into(), data);
    }
    // This test fixture models a legacy installation. Native-only additions
    // ship source and optional previews without a historical JSON package.
    all.retain(|_, seed| seed.package.contains_key(Path::new("manifest.json")));
    for (id, seed) in &mut all {
        if seed.source.is_empty() {
            return Err(io::Error::other(format!("Incomplete style: {id}")));
        }
        seed.source.insert(
            "AGENTS.md".into(),
            include_bytes!("studio/author-guide.md").to_vec(),
        );
        seed.package.insert(".puppyone-local".into(), b"1".to_vec());
    }
    Ok(all)
}

fn split(path: &Path) -> Option<(&str, &Path)> {
    let mut parts = path.iter();
    let id = parts.next()?.to_str()?;
    let rest = parts.as_path();
    (valid(id) && !rest.as_os_str().is_empty()).then_some((id, rest))
}

pub(super) fn directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    if !path.symlink_metadata()?.is_dir() {
        return Err(io::Error::other(format!(
            "Not a local directory: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn names(root: &Path) -> BTreeSet<String> {
    if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return BTreeSet::new();
    }
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .take(256)
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|s| valid(s))
        .collect()
}

// Refuse links and oversized trees during migration and update checks.
// Unknown files count as local edits, including files ignored by the compiler.
pub(super) fn snapshot(root: &Path) -> io::Result<Files> {
    let mut pending = vec![PathBuf::new()];
    let mut files = Files::new();
    let mut left = 16 * 1024 * 1024u64;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        let path = root.join(&dir);
        if !path.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("Unexpected link"));
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            count += 1;
            if count > 1024 || dir.components().count() > 12 {
                return Err(io::Error::other("Style too large"));
            }
            let ty = entry.file_type()?;
            let name = dir.join(entry.file_name());
            if ty.is_dir() {
                pending.push(name);
                continue;
            }
            if !ty.is_file() {
                return Err(io::Error::other("Unexpected style entry"));
            }
            let mut data = Vec::new();
            fs::File::open(entry.path())?
                .take(left + 1)
                .read_to_end(&mut data)?;
            left = left
                .checked_sub(data.len() as u64)
                .ok_or_else(|| io::Error::other("Style too large"))?;
            files.insert(name, data);
        }
    }
    Ok(files)
}

#[cfg(test)]
fn fingerprint(source: &Files, package: &Files) -> String {
    let mut hash = blake3::Hasher::new();
    for files in [source, package] {
        hash.update(&(files.len() as u64).to_le_bytes());
        for (name, data) in files {
            for part in name.components() {
                hash.update(part.as_os_str().as_encoded_bytes())
                    .update(&[0]);
            }
            hash.update(&[0]).update(blake3::hash(data).as_bytes());
        }
    }
    hash.finalize().to_hex().to_string()
}

pub(super) fn stage(parent: &Path, files: &Files) -> io::Result<tempfile::TempDir> {
    let tmp = tempfile::tempdir_in(parent)?;
    for (name, data) in files {
        let path = tmp.path().join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
    }
    Ok(tmp)
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

#[cfg(test)]
fn migrate(from: &Path, target: &Path, sources: bool) -> io::Result<()> {
    for id in names(from) {
        if sources && matches!(id.as_str(), "presets" | "static-examples") {
            continue;
        }
        let dest = target.join(&id);
        if exists(&dest) {
            continue;
        }
        let Ok(files) = snapshot(&from.join(&id)) else {
            continue;
        };
        let tmp = stage(target, &files)?;
        fs::rename(tmp.path(), dest)?;
    }
    Ok(())
}

#[cfg(test)]
fn seed(root: &Path, id: &str, seed: &Seed, restore: bool) -> io::Result<()> {
    let source = root.join("styles").join(id);
    let package = root.join("ui-templates").join(id);
    let receipt = root.join(".installed").join(id);
    let version = fingerprint(&seed.source, &seed.package);
    if !restore {
        if exists(&receipt) {
            if !receipt.symlink_metadata()?.is_file() || receipt.metadata()?.len() != 64 {
                return Ok(());
            }
            let Ok(old) = fs::read_to_string(&receipt) else {
                return Ok(());
            };
            if old == version && exists(&package) {
                return Ok(());
            }
            let Ok(local) = snapshot(&source) else {
                return Ok(());
            };
            if exists(&package) || local != seed.source {
                let Ok(compiled) = snapshot(&package) else {
                    return Ok(());
                };
                if fingerprint(&local, &compiled) != old {
                    return Ok(());
                }
            }
        } else if exists(&source) || exists(&package) {
            return Ok(());
        }
    }
    let src = stage(root, &seed.source)?;
    let out = stage(root, &seed.package)?;
    let backup = tempfile::Builder::new()
        .prefix(&format!("{id}-"))
        .tempdir_in(root.join("backups"))?;
    let backup = backup.keep();
    // Keep backups of replaced folders outside the scanner. Restore both
    // halves if the second rename or receipt write fails.
    let mut moved = Vec::new();
    let mut installed = Vec::new();
    let result = (|| -> io::Result<()> {
        for (path, stage, name) in [(&source, src, "styles"), (&package, out, "ui-templates")] {
            if exists(path) {
                let saved = backup.join(name);
                fs::rename(path, &saved)?;
                moved.push((path, saved));
            }
            fs::rename(stage.path(), path)?;
            installed.push(path);
        }
        let stamp = tempfile::NamedTempFile::new_in(root)?;
        fs::write(stamp.path(), version)?;
        stamp.persist(receipt).map_err(|e| e.error)?;
        Ok(())
    })();
    if result.is_err() {
        for path in installed {
            let _ = fs::rename(
                path,
                backup
                    .join(path.parent().unwrap().file_name().unwrap())
                    .with_extension("new"),
            );
        }
        for (path, saved) in moved {
            let _ = fs::rename(saved, path);
        }
    }
    let _ = fs::remove_dir(&backup);
    result
}

#[cfg(test)]
fn setup(root: &Path) -> io::Result<()> {
    directory(root)?;
    for name in ["styles", "ui-templates", ".installed", "backups"] {
        directory(&root.join(name))?;
    }
    Ok(())
}

/// Copy the trusted reference even if the user's editable sample has diverged.
pub(super) fn original(styles: &Path, id: &str) -> io::Result<tempfile::TempDir> {
    if !super::TemplateStore::bundled_ids().any(|v| v == id) {
        return Err(io::Error::other("Unknown built-in style"));
    }
    let stage = tempfile::tempdir_in(styles)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(KIT));
    let prefix = Path::new("styles").join(id);
    for entry in archive.entries()? {
        let mut file = entry?;
        let path = file.path()?.into_owned();
        let Ok(name) = path.strip_prefix(&prefix) else {
            continue;
        };
        let dest = stage.path().join(name);
        fs::create_dir_all(dest.parent().unwrap())?;
        file.unpack(&dest)?;
    }
    if stage.path().read_dir()?.next().is_none() {
        return Err(io::Error::other("Missing bundled source"));
    }
    fs::write(
        stage.path().join("AGENTS.md"),
        include_bytes!("studio/author-guide.md"),
    )?;
    Ok(stage)
}

/// Restore just the selected editable source. Official functions remain immutable.
pub(super) fn restore_source(root: &Path, id: &str) -> io::Result<()> {
    if !valid(id) || !env!("PUPPYONE_BUNDLED_STYLES").split(',').any(|v| v == id) {
        return Err(io::Error::other("No bundled original"));
    }
    directory(root)?;
    let styles = root.join("styles");
    directory(&styles)?;
    let backups = root.join("backups");
    directory(&backups)?;
    let stage = original(&styles, id)?;
    let source = styles.join(id);
    let mut saved = None;
    if exists(&source) {
        let dir = tempfile::Builder::new()
            .prefix(&format!("{id}-"))
            .tempdir_in(backups)?;
        let dest = dir.keep().join("styles");
        fs::rename(&source, &dest)?;
        saved = Some(dest);
    }
    if let Err(error) = fs::rename(stage.path(), &source) {
        if let Some(original) = saved {
            let _ = fs::rename(original, &source);
        }
        return Err(error);
    }
    Ok(())
}

/// Copy only missing examples. Never replace edits, or materialize
/// executable packages in a writable directory during normal startup.
pub(super) fn prepare_sources(root: &Path) -> io::Result<()> {
    directory(root)?;
    let styles = root.join("styles");
    directory(&styles)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(KIT));
    let mut fresh = BTreeMap::new();
    for entry in archive.entries()? {
        let mut file = entry?;
        let path = file.path()?.into_owned();
        let Some((id, name)) = path.strip_prefix("styles").ok().and_then(split) else {
            continue;
        };
        if exists(&styles.join(id)) {
            continue;
        }
        let dir = match fresh.entry(id.to_string()) {
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert(tempfile::tempdir_in(&styles)?)
            }
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
        };
        let dest = dir.path().join(name);
        fs::create_dir_all(dest.parent().unwrap())?;
        file.unpack(&dest)?;
    }
    for (id, dir) in fresh {
        fs::write(
            dir.path().join("AGENTS.md"),
            include_bytes!("studio/author-guide.md"),
        )?;
        if !exists(&styles.join(&id)) {
            fs::rename(dir.path(), styles.join(id))?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn install(root: &Path, legacy: Option<&Path>) -> io::Result<()> {
    setup(root)?;
    let flag = root.join(".installed/legacy-v1.done");
    if let Some(old) = legacy.filter(|old| *old != root)
        && !exists(&flag)
    {
        migrate(&old.join("templates"), &root.join("styles"), true)?;
        migrate(&old.join("ui-templates"), &root.join("ui-templates"), false)?;
        fs::File::create_new(flag)?;
    }
    for (id, files) in seeds()? {
        seed(root, &id, &files, false)?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn restore(root: &Path, id: &str) -> io::Result<()> {
    setup(root)?;
    let files = seeds()?
        .remove(id)
        .ok_or_else(|| io::Error::other("No bundled original"))?;
    seed(root, id, &files, true)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/integration/po_app/ui_templates/distribution.rs"]
mod integration_tests;
