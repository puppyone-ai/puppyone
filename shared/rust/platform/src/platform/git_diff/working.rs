//! A working revision owns an admitted descriptor under a retained root.
//! Paths cannot be reopened through symlinks and no read can exceed its budget.
use crate::platform::webview::files::{LocalRoot, OpenedFile};
use std::{
    fs::Metadata,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const CHUNK_BYTES: usize = 64 * 1024;
pub(super) const CANCELLED: &str = "Git diff reading was cancelled.";
const CHANGED: &str = "Working-tree revision changed while it was being read.";
const TOO_LARGE: &str = "The revision exceeds the diff resource budget.";

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

pub(super) struct Revision {
    root: LocalRoot,
    path: PathBuf,
    opened: OpenedFile,
    before: Metadata,
}
impl Revision {
    /// Directories have no bytes to preview; the caller may show metadata.
    pub(super) fn open(
        root: &Path,
        path: &str,
        cancel: &AtomicBool,
    ) -> Result<Option<Self>, String> {
        check_cancel(cancel)?;
        let root = LocalRoot::open(root).map_err(|e| e.to_string())?;
        let path = PathBuf::from(path);
        let metadata = root.metadata_exact(&path).map_err(|e| e.to_string())?;
        if metadata.is_dir() {
            return Ok(None);
        }
        let opened = root.file_exact(&path).map_err(|e| e.to_string())?;
        let before = opened.file.metadata().map_err(|e| e.to_string())?;
        check_cancel(cancel)?;
        Ok(Some(Self {
            root,
            path,
            opened,
            before,
        }))
    }
    pub(super) fn size(&self) -> u64 {
        self.before.len()
    }

    pub(super) fn read(mut self, max: u64, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        check_cancel(cancel)?;
        if self.size() > max {
            return Err(TOO_LARGE.into());
        }
        let bytes = read_bytes(&mut self.opened.file, max, cancel)?;
        self.validate(cancel)?;
        if bytes.len() as u64 != self.size() {
            return Err(CHANGED.into());
        }
        Ok(bytes)
    }
    pub(super) fn validate(&self, cancel: &AtomicBool) -> Result<(), String> {
        check_cancel(cancel)?;
        let after = self.opened.file.metadata().map_err(|e| e.to_string())?;
        let at_path = self
            .root
            .file_exact(&self.path)
            .map_err(|_| CHANGED.to_owned())?;
        let at_path = at_path.file.metadata().map_err(|e| e.to_string())?;
        check_cancel(cancel)?;
        if !same_snapshot(&self.before, &after) || !same_snapshot(&self.before, &at_path) {
            return Err(CHANGED.into());
        }
        Ok(())
    }
    pub(super) fn identity(&self) -> Option<String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let m = &self.before;
            Some(format!(
                "working:{}:{}:{}:{}:{}:{}:{}:{}",
                m.dev(),
                m.ino(),
                m.mode(),
                m.len(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec()
            ))
        }
        // Do not reuse mutable revisions on hosts without a complete native
        // file identity. Immutable Git blobs can still use the cache.
        #[cfg(not(unix))]
        {
            None
        }
    }
}

fn same_snapshot(a: &Metadata, b: &Metadata) -> bool {
    if a.len() != b.len() || a.modified().ok() != b.modified().ok() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (a.dev(), a.ino(), a.mode(), a.ctime(), a.ctime_nsec())
            != (b.dev(), b.ino(), b.mode(), b.ctime(), b.ctime_nsec())
        {
            return false;
        }
    }
    true
}

fn read_bytes(reader: &mut impl Read, max: u64, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; CHUNK_BYTES];
    loop {
        check_cancel(cancel)?;
        // At most one byte beyond the limit is read to detect growth, never
        // appended to the owned result. An adversarial reader cannot allocate
        // an unbounded Vec even when it never reaches EOF.
        let remaining = max.saturating_sub(bytes.len() as u64).saturating_add(1);
        let take = (remaining.min(CHUNK_BYTES as u64)) as usize;
        let count = reader
            .read(&mut buffer[..take])
            .map_err(|e| e.to_string())?;
        check_cancel(cancel)?;
        if count == 0 {
            return Ok(bytes);
        }
        if bytes.len() as u64 + count as u64 > max {
            return Err(TOO_LARGE.into());
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/source-control/integration/po_platform/git_diff/working.rs"]
mod integration_tests;
