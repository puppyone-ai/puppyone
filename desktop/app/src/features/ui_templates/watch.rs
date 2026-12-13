//! Watch only the root, candidate packages and declared views. Native recursive
//! watchers can drop nested events or traverse unbounded unrelated subtrees.
//! Record each stamp before reading its file so an edit during a scan is retried.
use super::{Catalog, load};
use cap_std::{
    fs::{Dir, FileType, Metadata},
    time::SystemTime,
};
use std::path::{Path, PathBuf};

#[derive(PartialEq)]
struct Stamp(FileType, u64, Option<SystemTime>);
fn stamp(root: &Dir, name: &Path) -> Option<Stamp> {
    let meta: Metadata = if name.as_os_str().is_empty() {
        root.dir_metadata()
    } else {
        root.symlink_metadata(name)
    }
    .ok()?;
    Some(Stamp(meta.file_type(), meta.len(), meta.modified().ok()))
}

#[derive(Default)]
pub(super) struct Revision(Vec<(PathBuf, Option<Stamp>)>);
impl Revision {
    pub fn track(&mut self, root: &Dir, name: impl AsRef<Path>) {
        let path = name.as_ref();
        self.0.push((path.to_owned(), stamp(root, path)));
    }

    pub fn refresh(&mut self, path: &Path, previous: &Catalog) -> Result<Option<Catalog>, String> {
        let root = load::root_dir(path)?;
        if !self.0.is_empty()
            && self
                .0
                .iter()
                .all(|(name, last)| stamp(&root, name) == *last)
        {
            return Ok(None);
        }
        let mut next = Self::default();
        let catalog = load::scan(&root, previous, &mut next)?;
        *self = next;
        Ok(Some(catalog))
    }
}
