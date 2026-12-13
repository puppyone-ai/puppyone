//! Seed editable Rust folders and ready-to-use, validated packages together.
//! Reading the catalog never compiles or executes the editable Rust.
use super::{presets, studio::workspace::KIT};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

type Files = BTreeMap<PathBuf, Vec<u8>>;
#[derive(Default)]
struct Seed {
    source: Files,
    package: Files,
}

pub(super) fn valid(id: &str) -> bool {
    po_ui_templates::package::valid_id(id) && id != "official"
}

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
    for (id, seed) in &mut all {
        if seed.source.is_empty() || !seed.package.contains_key(Path::new("manifest.json")) {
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

fn directory(path: &Path) -> io::Result<()> {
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
fn snapshot(root: &Path) -> io::Result<Files> {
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

fn stage(parent: &Path, files: &Files) -> io::Result<tempfile::TempDir> {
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

fn setup(root: &Path) -> io::Result<()> {
    directory(root)?;
    for name in ["styles", "ui-templates", ".installed", "backups"] {
        directory(&root.join(name))?;
    }
    Ok(())
}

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

pub(super) fn restore(root: &Path, id: &str) -> io::Result<()> {
    setup(root)?;
    let files = seeds()?
        .remove(id)
        .ok_or_else(|| io::Error::other("No bundled original"))?;
    seed(root, id, &files, true)
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::features::ui_templates::{Catalog, TemplateStore, watch};

    #[test]
    fn clean_install_is_a_data_only_catalog_with_an_editable_default() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        install(root, None).unwrap();
        let ids = names(&root.join("styles"));
        assert_eq!(
            ids,
            TemplateStore::bundled_ids().map(str::to_owned).collect()
        );
        assert_eq!(ids.len(), 12);
        assert!(root.join("styles/default/main.rs").is_file());
        assert!(root.join("styles/board/chat/activity.rs").is_file());
        let catalog = watch::Revision::default()
            .refresh(&root.join("ui-templates"), &Catalog::default())
            .unwrap()
            .unwrap();
        assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
        assert_eq!(catalog.bundles.len(), ids.len());
        assert_eq!(catalog.packages["default"].len(), 5);
        let store = TemplateStore {
            catalog,
            ..Default::default()
        };
        assert_eq!(store.workbench_choice(None), Some("default"));
        assert_eq!(store.workbench_choice(Some("official")), None);
        assert!(store.skin(None).preview.is_some());
        assert!(store.skin(Some("official")).preview.is_none());
        assert_eq!(
            store.resolve(&Default::default()),
            *super::super::builtin("computer_grid").unwrap()
        );
    }

    #[test]
    fn upgrades_preserve_edits_and_deletions_and_restore_keeps_a_backup() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        setup(root).unwrap();
        let mut data = seeds().unwrap().remove("paper").unwrap();
        let path = root.join("styles/paper/theme.rs");
        seed(root, "paper", &data, false).unwrap();
        data.source.insert("theme.rs".into(), b"upgrade".to_vec());
        seed(root, "paper", &data, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"upgrade");
        fs::write(&path, b"my edits").unwrap();
        data.source
            .insert("theme.rs".into(), b"new release".to_vec());
        seed(root, "paper", &data, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"my edits");
        restore(root, "paper").unwrap();
        assert!(fs::read_dir(root.join("backups")).unwrap().flatten()
            .any(|e| fs::read(e.path().join("styles/theme.rs")).is_ok_and(|v| v == b"my edits")));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
        install(root, None).unwrap();
        assert!(!path.exists());
        assert!(restore(root, "../paper").is_err());
        restore(root, "paper").unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn migration_is_copy_only_and_imports_the_old_workspace_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Appearance");
        let old = temp.path().join("legacy");
        let src = old.join("templates/my-template");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("theme.rs"), "colors").unwrap();
        fs::create_dir_all(old.join("ui-templates/other")).unwrap();
        fs::write(old.join("ui-templates/other/manifest.json"), "data").unwrap();
        fs::create_dir_all(root.join("styles/soda")).unwrap();
        fs::write(root.join("styles/soda/theme.rs"), "personal").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&src, old.join("templates/linked")).unwrap();
        install(&root, Some(&old)).unwrap();
        assert_eq!(
            fs::read(root.join("styles/soda/theme.rs")).unwrap(),
            b"personal"
        );
        assert!(root.join("ui-templates/other/manifest.json").exists());
        assert!(!root.join("styles/linked").exists());
        let migrated = root.join("styles/my-template/theme.rs");
        assert_eq!(fs::read(&migrated).unwrap(), b"colors");
        fs::remove_file(&migrated).unwrap();
        install(&root, Some(&old)).unwrap();
        assert!(!migrated.exists());
        assert!(src.join("theme.rs").is_file());
    }
}
