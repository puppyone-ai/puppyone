//! File work for the author session. A template install is never a source directory.
#[cfg(test)]
use super::super::{Catalog, load, watch};
use crate::platform::paths;
#[cfg(test)]
use crate::platform::template_tools;
#[cfg(test)]
use po_ui_templates::areas::AREAS;
#[cfg(test)]
use po_ui_templates::{
    bundle::{Adaptive, PAIR_LIMIT, PORTRAIT_AREA, asset_limit, image_name},
    live::{self, Package},
};
#[cfg(test)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[cfg(test)]
pub(crate) const ID: &str = "my-template";
#[cfg(test)]
const OWNER: &str = ".puppyone-local";
pub(super) const MAX_SOURCE: u64 = 4 * 1024 * 1024;

#[cfg(test)]
pub(super) struct Trial {
    stage: tempfile::TempDir,
    pub catalog: Catalog,
    signature: blake3::Hash,
}
#[cfg(test)]
impl Trial {
    fn packages(&self) -> PathBuf {
        self.stage.path().join("packages")
    }
}

pub(in crate::features::ui_templates) fn cache_dir() -> PathBuf {
    paths::appearance_cache_dir().join("template-builder")
}

#[derive(Clone)]
pub(super) struct Workspace {
    pub id: String,
    pub config: PathBuf,
    pub cache: PathBuf,
}
impl Workspace {
    pub fn current(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            config: super::super::appearance_dir(),
            cache: cache_dir(),
        }
    }
    pub fn source(&self) -> PathBuf {
        self.config.join("styles").join(&self.id)
    }
    #[cfg(test)]
    pub fn output(&self) -> PathBuf {
        self.config.join("ui-templates").join(&self.id)
    }
    #[cfg(test)]
    pub(super) fn legacy_sdk(&self) -> Result<PathBuf, String> {
        use super::super::legacy::KIT;
        static KEY: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| blake3::hash(&KIT).to_hex()[..16].to_owned());
        let sdk = self.cache.join(format!("sdk-v2-{}", *KEY));
        if !sdk.exists() {
            let tmp = tempfile::tempdir_in(&self.cache).map_err(err)?;
            let decoder = flate2::read::GzDecoder::new(KIT.as_slice());
            // Archives are reproducible (mtime zero). A shared Cargo target
            // must see new sources as newer than the previous SDK's build.rs.
            let mut archive = tar::Archive::new(decoder);
            archive.set_preserve_mtime(false);
            archive.unpack(tmp.path()).map_err(err)?;
            fs::rename(tmp.path(), &sdk)
                .or_else(|e| if sdk.is_dir() { Ok(()) } else { Err(e) })
                .map_err(err)?;
        }
        regular_dir(&sdk)?;
        Ok(sdk)
    }

    /// Validate the draft without unpacking a compiler or replacing any edits.
    pub fn prepare(&self) -> Result<PathBuf, String> {
        regular_dir(&self.cache)?;
        let source = self.source();
        if !super::super::distribution::valid(&self.id)
            || !self
                .config
                .join("styles")
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir())
            || !source.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            return Err("Missing local style directory".into());
        }
        Ok(source)
    }

    #[cfg(test)]
    pub fn create(&self) -> Result<PathBuf, String> {
        if !super::super::distribution::valid(&self.id) {
            return Err("Invalid style id".into());
        }
        let root = self.config.join("styles");
        regular_dir(&root)?;
        let seed = tempfile::tempdir_in(&root).map_err(err)?;
        for area in AREAS {
            subdir(seed.path(), area)?;
        }
        create_once(
            &seed.path().join("AGENTS.md"),
            include_bytes!("author-guide.md"),
        )?;
        let source = self.source();
        if source.symlink_metadata().is_ok() || self.output().symlink_metadata().is_ok() {
            return Err("Style already exists".into());
        }
        fs::rename(seed.path(), &source).map_err(err)?;
        Ok(source)
    }

    pub fn theme_source(&self) -> Result<PathBuf, String> {
        let file = self.prepare()?.join("theme.rs");
        if !file.exists() {
            create_once(
                &file.with_file_name("palette.rs"),
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../styles/default/palette.rs"
                )),
            )?;
            create_once(
                &file,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../styles/default/theme.rs"
                )),
            )?;
        }
        if !file.symlink_metadata().map_err(err)?.is_file() {
            return Err("Expected a local theme.rs".into());
        }
        Ok(file)
    }

    pub fn signature(&self) -> Result<blake3::Hash, String> {
        fingerprint(&self.source(), None)
    }

    #[cfg(test)]
    pub fn build(
        &self,
        before: blake3::Hash,
        cancel: &AtomicBool,
    ) -> Result<Option<blake3::Hash>, String> {
        self.preview(before, cancel)?
            .map(|trial| self.publish(&trial.packages(), cancel))
            .transpose()
    }

    #[cfg(test)]
    pub fn preview(
        &self,
        before: blake3::Hash,
        cancel: &AtomicBool,
    ) -> Result<Option<Trial>, String> {
        let stage = tempfile::tempdir_in(&self.cache).map_err(err)?;
        let root = stage.path().join("packages");
        regular_dir(&root)?;
        let out = root.join(&self.id);
        self.export(stage.path(), &out, cancel)?;
        if cancel.load(Ordering::Acquire) || self.signature()? != before {
            return Ok(None);
        }
        let catalog = self.validate(&root)?;
        Ok(Some(Trial {
            stage,
            catalog,
            signature: before,
        }))
    }

    #[cfg(test)]
    fn validate(&self, stage: &Path) -> Result<Catalog, String> {
        let id = self.id.as_str();
        let catalog = load::scan(
            &load::root_dir(stage)?,
            &Catalog::default(),
            &mut watch::Revision::default(),
        )?;
        if let Some(e) = catalog.errors.get(id) {
            return Err(e.clone());
        }
        if !catalog.bundles.contains_key(id) {
            return Err("Missing compiled template".into());
        }
        Ok(catalog)
    }

    #[cfg(test)]
    pub fn apply(&self, trial: &Trial, cancel: &AtomicBool) -> Result<(), String> {
        if self.signature()? != trial.signature {
            return Err("Source changed. Restart preview to apply the new version.".into());
        }
        self.publish(&trial.packages(), cancel).map(|_| ())
    }

    /// Read only bounded, revalidated data. Write the manifest last, after
    /// both modes and all content-addressed assets have passed the host loader.
    #[cfg(test)]
    pub(super) fn publish(
        &self,
        stage: &Path,
        cancel: &AtomicBool,
    ) -> Result<blake3::Hash, String> {
        let id = self.id.as_str();
        let staged = stage.join(id);
        self.validate(stage)?;
        let bytes = bounded_read(&staged.join("manifest.json"), live::MAX_MANIFEST as u64)?;
        let dynamic = live_package(&bytes, id)?;
        let pair = match &dynamic {
            Some(p) => &p.base,
            None => &Adaptive::parse(&bytes, id)?,
        };
        let dest = self.output();
        regular_dir(&self.config.join("ui-templates"))?;
        if !dest.exists() {
            fs::create_dir(&dest).map_err(err)?;
            create_once(&dest.join(OWNER), b"1")?;
        }
        if !dest.symlink_metadata().is_ok_and(|s| s.is_dir())
            || !bounded_read(&dest.join(OWNER), 1).is_ok_and(|bytes| bytes == b"1")
        {
            return Err(format!(
                "Existing package is not managed by this workspace: {}",
                dest.display()
            ));
        }
        // An edit can replace large pictures. Only retire files belonging to
        // the previous manifest after the new one has been committed.
        let previous = bounded_read(&dest.join("manifest.json"), live::MAX_MANIFEST as u64).ok();
        let old_live = previous
            .as_ref()
            .and_then(|b| live_package(b, id).ok().flatten());
        let old = previous.as_ref().and_then(|b| Adaptive::parse(b, id).ok());
        if let Some(p) = &dynamic {
            let name = p.module_name();
            let module = bounded_read(&staged.join(&name), live::MAX_MODULE as u64)?;
            p.verify(&module)?;
            atomic_write(&dest, &name, &module)?;
        }
        let mut paths = BTreeSet::new();
        for (area, digest) in pair.light.images.iter().chain(&pair.dark.images) {
            let name = image_name(area, digest)?;
            if !paths.insert((area, name.clone())) {
                continue;
            }
            let dir = subdir(&dest, area)?;
            let art = bounded_read(&staged.join(area).join(&name), asset_limit(area) as u64)?;
            if blake3::hash(&art).to_hex().as_str() != digest {
                return Err("Wallpaper changed during export".into());
            }
            atomic_write(&dir, &name, &art)?;
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        atomic_write(&dest, "manifest.json", &bytes)?;
        if let Some(prior) = &old_live
            && !dynamic.as_ref().is_some_and(|p| p.digest == prior.digest)
        {
            let path = dest.join(prior.module_name());
            if bounded_read(&path, live::MAX_MODULE as u64).is_ok_and(|b| prior.verify(&b).is_ok())
            {
                let _ = fs::remove_file(path);
            }
        }
        if let Some(old) = old.as_ref().or_else(|| old_live.as_ref().map(|p| &p.base)) {
            for (area, digest) in old.light.images.iter().chain(&old.dark.images) {
                // Do not touch files which were modified by hand or directory links.
                let Ok(name) = image_name(area, digest) else {
                    continue;
                };
                if paths.contains(&(area, name.clone())) {
                    continue;
                }
                let mut dir = dest.clone();
                if !area.split('/').all(|part| {
                    dir.push(part);
                    dir.symlink_metadata().is_ok_and(|s| s.is_dir())
                }) {
                    continue;
                }
                let path = dir.join(&name);
                let limit = asset_limit(area) as u64;
                if bounded_read(&path, limit)
                    .is_ok_and(|data| blake3::hash(&data).to_hex().as_str() == digest)
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(blake3::hash(&bytes))
    }
}
/// A generation and its draft have different roots. Hash the exact same
/// relative inputs whether checking the editor, staging or reopening a look.
pub(in crate::features::ui_templates) fn fingerprint(
    root: &Path,
    copy_to: Option<&Path>,
) -> Result<blake3::Hash, String> {
    if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Missing local template directory".into());
    }
    let mut hash = blake3::Hasher::new();
    if let Some(dest) = copy_to {
        fs::create_dir(dest).map_err(err)?;
    }
    for path in inputs(root)? {
        let relative = path.strip_prefix(root).map_err(|e| e.to_string())?;
        let bytes = bounded_read(&path, MAX_SOURCE)?;
        hash_input(&mut hash, relative, &bytes);
        if let Some(dest) = copy_to {
            let file = dest.join(relative);
            fs::create_dir_all(file.parent().unwrap()).map_err(err)?;
            fs::write(file, bytes).map_err(err)?;
        }
    }
    Ok(hash.finalize())
}
pub(in crate::features::ui_templates) fn hash_input(
    h: &mut blake3::Hasher,
    path: &Path,
    bytes: &[u8],
) {
    h.update(path.as_os_str().as_encoded_bytes())
        .update(&[0])
        .update(blake3::hash(bytes).as_bytes());
}

pub(in crate::features::ui_templates) fn bounded_read(
    path: &Path,
    max: u64,
) -> Result<Vec<u8>, String> {
    if !path.symlink_metadata().map_err(err)?.is_file() {
        return Err("Expected a regular file".into());
    }
    let mut buf = Vec::new();
    fs::File::open(path)
        .map_err(err)?
        .take(max + 1)
        .read_to_end(&mut buf)
        .map_err(err)?;
    if buf.len() as u64 > max {
        return Err("File exceeds template limit".into());
    }
    Ok(buf)
}
fn err(e: std::io::Error) -> String {
    e.to_string()
}
pub(super) fn regular_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(err)?;
    if path.symlink_metadata().map_err(err)?.is_dir() {
        Ok(())
    } else {
        Err(format!("Expected local directory: {}", path.display()))
    }
}
#[cfg(test)]
fn subdir(parent: &Path, area: &str) -> Result<PathBuf, String> {
    let mut path = parent.to_owned();
    for name in area.split('/') {
        path.push(name);
        regular_dir(&path)?;
    }
    Ok(path)
}
fn create_once(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(path.parent().unwrap()).map_err(err)?;
    file.write_all(bytes).map_err(err)?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(err(e.error)),
    }
}
pub(in crate::features::ui_templates) fn atomic_write(
    dir: &Path,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(dir).map_err(err)?;
    file.write_all(bytes).map_err(err)?;
    file.persist(dir.join(name)).map_err(|e| err(e.error))?;
    Ok(())
}

pub(in crate::features::ui_templates) fn inputs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = vec![];
    let mut queue = vec![(root.to_path_buf(), 0usize)];
    let mut total = 0u64;
    let mut entries = 0;
    while let Some((dir, depth)) = queue.pop() {
        for item in fs::read_dir(&dir).map_err(err)? {
            entries += 1;
            if entries > 1024 || depth > 12 {
                return Err("too many files or nested directories".into());
            }
            let item = item.map_err(err)?;
            let path = item.path();
            let ty = item.file_type().map_err(err)?;
            if ty.is_symlink()
                || matches!(
                    item.file_name().to_str(),
                    Some(
                        "Cargo.toml"
                            | "build.rs"
                            | ".cargo"
                            | "rust-toolchain"
                            | "rust-toolchain.toml"
                    )
                )
            {
                return Err(format!("unsupported template entry {}", path.display()));
            }
            if ty.is_dir() {
                if !matches!(item.file_name().to_str(), Some(".git" | "target")) {
                    queue.push((path, depth + 1));
                }
                continue;
            }
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "jpg" | "png")
            ) {
                continue;
            }
            total = total.saturating_add(item.metadata().map_err(err)?.len());
            if !ty.is_file() || total > MAX_SOURCE || files.len() >= 128 {
                return Err("Expected at most 128 local template files and 4 MiB".into());
            }
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}
#[cfg(test)]
fn live_package(bytes: &[u8], id: &str) -> Result<Option<Package>, String> {
    #[derive(serde::Deserialize)]
    struct Version {
        schema_version: u8,
    }
    let version: Version = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    (version.schema_version == 4)
        .then(|| Package::parse(bytes, id))
        .transpose()
}

impl Workspace {
    #[cfg(test)]
    fn export(&self, stage: &Path, out: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let id = self.id.as_str();
        let src = self.source();
        let native = stage.join("static");
        let guest = stage.join("source");
        let mut registry = po_ui_templates::source::Registry::default();
        let mut has_static = false;
        // Compile a private, bounded snapshot. Path attributes refer to fixed entry
        // names. User modules cannot change the enclosing Cargo workspace.
        for path in inputs(&src)? {
            let name = path.strip_prefix(&src).map_err(|e| e.to_string())?;
            let bytes = bounded_read(&path, MAX_SOURCE)?;
            let copy = |root: &Path| -> Result<(), String> {
                let dest = root.join(name);
                regular_dir(dest.parent().unwrap())?;
                fs::write(dest, &bytes).map_err(err)
            };
            copy(&guest)?;
            if !registry.add_isolated(name, &bytes, super::super::scene::worker)? {
                let area = name
                    .parent()
                    .and_then(Path::to_str)
                    .unwrap_or_default()
                    .replace('\\', "/");
                if name == Path::new("palette.rs") || area == "variants" {
                    copy(&native)?;
                } else if name == Path::new("theme.rs")
                    || area == PORTRAIT_AREA
                    || AREAS.contains(&area.as_str())
                {
                    has_static |= name.extension().is_some_and(|e| e == "rs");
                    copy(&native)?;
                }
            }
        }
        let manifest = out.join("manifest.json");
        if has_static {
            template_tools::build(&self.cache, &self.legacy_sdk()?, &native, out, cancel)?;
        } else {
            regular_dir(out)?;
            atomic_write(out, "manifest.json", &default_snapshot(id)?)?;
        }
        if let Some(modules) = registry.finish() {
            fs::write(stage.join("guest.rs"), modules).map_err(err)?;
            template_tools::build_view(&self.cache, &self.legacy_sdk()?, stage, cancel)?;
            let module = bounded_read(&stage.join("view.wasm"), live::MAX_MODULE as u64)?;
            let bytes = Package::wrap(&bounded_read(&manifest, PAIR_LIMIT as u64)?, id, &module)?;
            let p = Package::parse(&bytes, id)?;
            atomic_write(out, &p.module_name(), &module)?;
            atomic_write(out, "manifest.json", &bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
fn default_snapshot(id: &str) -> Result<Vec<u8>, String> {
    use po_ui_templates::{bundle::Bundle, surface::Region};
    let base = || {
        let mut b = Bundle {
            schema_version: 2,
            id: id.into(),
            ..Default::default()
        };
        b.templates.insert(
            Region::Workbench,
            super::super::official().layout(Region::Workbench).clone(),
        );
        b
    };
    serde_json::to_vec(&Adaptive {
        schema_version: 3,
        id: id.into(),
        light: base(),
        dark: base(),
    })
    .map_err(|e| e.to_string())
}
