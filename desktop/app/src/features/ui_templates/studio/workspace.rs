//! File work for the author session. A template install is never a source directory.
use super::super::{Catalog, load, watch};
use crate::platform::{paths, template_tools};
use po_ui_templates::{
    areas::AREAS,
    bundle::{Adaptive, PAIR_LIMIT, asset_name},
};
use std::collections::BTreeSet;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::NamedTempFile;

const KIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/template-kit.tar.gz"));
pub(crate) const ID: &str = "my-template";
const OWNER: &str = ".puppyone-local";
const MAX_SOURCE: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Workspace {
    pub config: PathBuf,
    pub cache: PathBuf,
}
impl Workspace {
    pub fn current() -> Self {
        Self {
            config: paths::config_dir(),
            cache: paths::cache_dir().join("template-builder"),
        }
    }
    pub fn source(&self) -> PathBuf {
        self.config.join("templates").join(ID)
    }
    pub fn output(&self) -> PathBuf {
        self.config.join("ui-templates").join(ID)
    }
    fn sdk(&self) -> PathBuf {
        static KEY: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| blake3::hash(KIT).to_hex()[..16].to_owned());
        self.cache.join(format!("sdk-v2-{}", *KEY))
    }

    /// Refresh only the versioned SDK cache. Never replace an author's edits
    /// or recreate a file that was deliberately deleted from an existing draft.
    pub fn prepare(&self) -> Result<PathBuf, String> {
        regular_dir(&self.cache)?;
        let sdk = self.sdk();
        if !sdk.exists() {
            let tmp = tempfile::tempdir_in(&self.cache).map_err(err)?;
            let decoder = flate2::read::GzDecoder::new(KIT);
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
        let root = self.config.join("templates");
        regular_dir(&root)?;
        let examples = sdk.join("desktop/ui-templates/examples");
        let official = examples.join("official");
        copy_sources(&official, &root.join("official"))?;
        let presets = subdir(&root, "presets")?;
        for entry in fs::read_dir(examples.join("presets")).map_err(err)? {
            let entry = entry.map_err(err)?;
            if entry.file_type().map_err(err)?.is_dir() {
                copy_sources(&entry.path(), &presets.join(entry.file_name()))?;
            }
        }
        let source = self.source();
        if !source.exists() {
            let seed = tempfile::tempdir_in(&root).map_err(err)?;
            copy_sources(&official, seed.path())?;
            fs::rename(seed.path(), &source).map_err(err)?;
        }
        regular_dir(&source)?;
        create_once(&source.join("AGENTS.md"), include_bytes!("author-guide.md"))?;
        Ok(source)
    }

    pub fn theme_source(&self) -> Result<PathBuf, String> {
        let file = self.prepare()?.join("theme.rs");
        let sample = self
            .sdk()
            .join("desktop/ui-templates/examples/official/theme.rs");
        create_once(&file, &fs::read(sample).map_err(err)?)?;
        if !file.symlink_metadata().map_err(err)?.is_file() {
            return Err("Expected a local theme.rs".into());
        }
        Ok(file)
    }

    pub fn signature(&self) -> Result<blake3::Hash, String> {
        let source = self.source();
        if !source.symlink_metadata().is_ok_and(|s| s.is_dir()) {
            return Err("Missing local template directory".into());
        }
        let mut files = Vec::new();
        let mut total = 0;
        let theme = source.join("theme.rs");
        match theme.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_SOURCE => {
                total = meta.len();
                files.push(theme);
            }
            Ok(_) => return Err("Expected a regular local theme.rs up to 4 MiB".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err(e)),
        }
        for area in AREAS {
            let dir = source.join(area);
            if !dir.try_exists().map_err(err)? {
                continue;
            }
            if !dir.symlink_metadata().map_err(err)?.is_dir() {
                return Err(format!("Not a local directory: {area}"));
            }
            for item in fs::read_dir(&dir).map_err(err)? {
                let path = item.map_err(err)?.path();
                if !matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("rs" | "jpg")
                ) {
                    continue;
                }
                let meta = path.symlink_metadata().map_err(err)?;
                total += meta.len();
                if !meta.is_file() || total > MAX_SOURCE || files.len() >= 128 {
                    return Err(
                        "Expected regular local template files, at most 128 files and 4 MiB".into(),
                    );
                }
                files.push(path);
            }
        }
        files.sort();
        let mut hash = blake3::Hasher::new();
        for path in files {
            let data = bounded_read(&path, MAX_SOURCE)?;
            hash.update(path.as_os_str().as_encoded_bytes())
                .update(&[0])
                .update(blake3::hash(&data).as_bytes());
        }
        Ok(hash.finalize())
    }

    pub fn build(
        &self,
        before: blake3::Hash,
        cancel: &AtomicBool,
    ) -> Result<Option<blake3::Hash>, String> {
        let stage = tempfile::tempdir_in(&self.cache).map_err(err)?;
        let out = stage.path().join(ID);
        template_tools::build(&self.cache, &self.sdk(), &self.source(), &out, cancel)?;
        if cancel.load(Ordering::Acquire) || self.signature()? != before {
            return Ok(None);
        }
        self.publish(stage.path(), cancel).map(Some)
    }

    /// Read only bounded, revalidated data. Write the manifest last, after
    /// both modes and all content-addressed assets have passed the host loader.
    pub(super) fn publish(
        &self,
        stage: &Path,
        cancel: &AtomicBool,
    ) -> Result<blake3::Hash, String> {
        let staged = stage.join(ID);
        let catalog = load::scan(
            &load::root_dir(stage)?,
            &Catalog::default(),
            &mut watch::Revision::default(),
        )?;
        if let Some(e) = catalog.errors.get(ID) {
            return Err(e.clone());
        }
        if !catalog.bundles.contains_key(ID) {
            return Err("Missing compiled template".into());
        }
        let bytes = bounded_read(&staged.join("manifest.json"), PAIR_LIMIT as u64)?;
        let pair = Adaptive::parse(&bytes, ID)?;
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
        let old = bounded_read(&dest.join("manifest.json"), PAIR_LIMIT as u64)
            .ok()
            .and_then(|data| Adaptive::parse(&data, ID).ok());
        let mut paths = BTreeSet::new();
        for (area, digest) in pair.light.images.iter().chain(&pair.dark.images) {
            let name = asset_name(digest)?;
            if !paths.insert((area, name.clone())) {
                continue;
            }
            let dir = subdir(&dest, area)?;
            let art = bounded_read(
                &staged.join(area).join(&name),
                po_ui_templates::package::MAX_WALLPAPER_BYTES as u64,
            )?;
            if blake3::hash(&art).to_hex().as_str() != digest {
                return Err("Wallpaper changed during export".into());
            }
            atomic_write(&dir, &name, &art)?;
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        atomic_write(&dest, "manifest.json", &bytes)?;
        if let Some(old) = old {
            for (area, digest) in old.light.images.iter().chain(&old.dark.images) {
                // Do not touch files which were modified by hand or directory links.
                let Ok(name) = asset_name(digest) else {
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
                let limit = po_ui_templates::package::MAX_WALLPAPER_BYTES as u64;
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
/// Copy only source files from the embedded kit. Never import code from
/// another editable directory into the trusted, automatically built draft.
fn copy_sources(from: &Path, to: &Path) -> Result<(), String> {
    regular_dir(to)?;
    let theme = from.join("theme.rs");
    if theme.is_file() {
        create_once(&to.join("theme.rs"), &fs::read(theme).map_err(err)?)?;
    }
    for area in AREAS {
        let source = from.join(area);
        if !source.is_dir() {
            continue;
        }
        let dest = subdir(to, area)?;
        for file in fs::read_dir(source).map_err(err)? {
            let file = file.map_err(err)?;
            if file.file_type().map_err(err)?.is_file() {
                create_once(
                    &dest.join(file.file_name()),
                    &fs::read(file.path()).map_err(err)?,
                )?;
            }
        }
    }
    Ok(())
}

fn bounded_read(path: &Path, max: u64) -> Result<Vec<u8>, String> {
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
fn regular_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(err)?;
    if path.symlink_metadata().map_err(err)?.is_dir() {
        Ok(())
    } else {
        Err(format!("Expected local directory: {}", path.display()))
    }
}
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
fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(dir).map_err(err)?;
    file.write_all(bytes).map_err(err)?;
    file.persist(dir.join(name)).map_err(|e| err(e.error))?;
    Ok(())
}
