use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// `GIT_METADATA_SNAPSHOT_MAX_ENTRIES`.
pub(super) const MAX_ENTRIES: usize = 10_000;
const FILES: [&str; 16] = [
    "HEAD",
    "index",
    "config",
    "packed-refs",
    "FETCH_HEAD",
    "ORIG_HEAD",
    "MERGE_HEAD",
    "MERGE_MSG",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
    "BISECT_LOG",
    "BISECT_START",
    "shallow",
    "commondir",
    "gitdir",
];
const TREES: [&str; 4] = ["refs", "rebase-merge", "rebase-apply", "sequencer"];

/// `readGitMetadataSnapshot`: a digest of Git-resolved metadata only — no
/// file contents, object database, logs or work tree. A directory counts by
/// its identity and its (bounded, sorted) children; a file by identity,
/// mode, size and times. `None` when it exceeds its budget.
#[cfg(test)]
pub(super) fn snapshot(top_level: &Path, git_dir: &Path, common: &Path) -> Option<String> {
    snapshot_with(
        top_level,
        git_dir,
        common,
        &AtomicBool::new(false),
        MAX_ENTRIES,
    )
}

pub(super) fn snapshot_with(
    top_level: &Path,
    git_dir: &Path,
    common: &Path,
    cancelled: &AtomicBool,
    max_entries: usize,
) -> Option<String> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    struct Walk<'a> {
        hash: blake3::Hasher,
        entries: usize,
        max_entries: usize,
        cancelled: &'a AtomicBool,
    }
    impl Walk<'_> {
        fn inspect(&mut self, location: &Path, recursive: bool) -> Option<()> {
            if self.cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let info = match std::fs::symlink_metadata(location) {
                Ok(info) => info,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    return Some(());
                }
                Err(_) => return None,
            };
            let kind = info.file_type();
            if !kind.is_file() && !kind.is_dir() && !kind.is_symlink() {
                return Some(());
            }
            self.entries += 1;
            if self.entries > self.max_entries {
                return None;
            }
            // Directory times move with ignored lock and object activity.
            // Coarse filesystem timestamp ticks (Linux 4ms jiffies, Windows
            // 15.6ms NTFS ticks) can coalesce same-length in-place writes to
            // tiny Git ref/state files (e.g. `HEAD`, `refs/heads/*`), so include
            // a digest for tiny regular metadata files (`symlink_metadata`
            // guarantees `kind.is_file()` is false for symlinks).
            let content_tag = if kind.is_file() && info.len() <= 4096 {
                std::fs::read(location)
                    .ok()
                    .map(|b| blake3::hash(&b).to_hex().to_string())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            #[cfg(unix)]
            let version = {
                use std::os::unix::fs::MetadataExt;
                if kind.is_dir() {
                    format!("{}:{}", info.dev(), info.ino())
                } else {
                    format!(
                        "{}:{}:{}:{}:{}.{}:{}.{}:{content_tag}",
                        info.dev(),
                        info.ino(),
                        info.mode(),
                        info.size(),
                        info.mtime(),
                        info.mtime_nsec(),
                        info.ctime(),
                        info.ctime_nsec()
                    )
                }
            };
            #[cfg(not(unix))]
            let version = {
                let (dev, ino) = crate::platform::fs::path_identity(location).unwrap_or((0, 0));
                if kind.is_dir() {
                    format!("{dev}:{ino}")
                } else {
                    let mtime_ns = info
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos());
                    format!("{dev}:{ino}:{}:{mtime_ns}:{content_tag}", info.len())
                }
            };
            self.hash.update(location.as_os_str().as_encoded_bytes());
            self.hash.update(b"\0");
            self.hash.update(version.as_bytes());
            self.hash.update(b"\0");
            if !recursive || !kind.is_dir() {
                return Some(());
            }
            if std::fs::canonicalize(location).ok()? != location {
                return None;
            }
            let mut children = Vec::new();
            for entry in std::fs::read_dir(location).ok()? {
                if self.cancelled.load(Ordering::Relaxed)
                    || children.len() + self.entries >= self.max_entries
                {
                    return None;
                }
                children.push(entry.ok()?.file_name());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let after = std::fs::symlink_metadata(location).ok()?;
                if after.dev() != info.dev()
                    || after.ino() != info.ino()
                    || std::fs::canonicalize(location).ok()? != location
                {
                    return None;
                }
            }
            #[cfg(not(unix))]
            {
                if std::fs::canonicalize(location).ok()? != location {
                    return None;
                }
            }
            children.sort();
            for name in children {
                let text = name.to_string_lossy();
                if text.ends_with(".lock") || text.ends_with(".cookie") || text == "cookies" {
                    continue;
                }
                self.inspect(&location.join(&name), true)?;
            }
            Some(())
        }
    }
    let mut walk = Walk {
        hash: blake3::Hasher::new(),
        entries: 0,
        max_entries,
        cancelled,
    };
    walk.inspect(&top_level.join(".git"), false)?;
    let mut directories = vec![git_dir.to_path_buf(), common.to_path_buf()];
    directories.sort();
    directories.dedup();
    for directory in directories {
        for file in FILES {
            walk.inspect(&directory.join(file), false)?;
        }
        for tree in TREES {
            walk.inspect(&directory.join(tree), true)?;
        }
    }
    (!cancelled.load(Ordering::Relaxed)).then(|| walk.hash.finalize().to_hex().to_string())
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/source-control/integration/po_platform/git_watch/snapshot.rs"]
mod integration_tests;
