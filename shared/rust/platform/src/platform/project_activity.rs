//! When a project last changed, for the homepage (`readWorkspaceModifiedAt`
//! in `electron/local-api/files/workspace-activity.mjs`). Read-only and bounded: it
//! never uses the opening time and never reads file contents.
//!
//! - A Git repository: the newest of the HEAD commit time and the change
//!   times of the paths `git status` reports (a removed path counts its
//!   nearest surviving parent).
//! - Any other folder: the newest file modification time.
//! - Unknown (`None`) past 1024 entries, on a Git failure other than "not a
//!   repository", or when nothing could be read.
use super::{git, process};
use std::{
    fs,
    path::{Component, Path},
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// `MAX_ENTRIES`: an incomplete scan is unknown, not a falsely precise time.
const MAX_ENTRIES: usize = 1024;
/// Names that never count as project activity (`INTERNAL`).
const INTERNAL: [&str; 4] = [".git", ".puppyone", ".DS_Store", "node_modules"];
/// The product gives each Git read two seconds.
const GIT_TIMEOUT: Duration = Duration::from_secs(2);

pub fn last_modified(root: &Path) -> Option<SystemTime> {
    let cancel = AtomicBool::new(false);
    let run = |args: &[&str]| {
        process::run(
            git::git_executable(),
            args,
            root,
            None,
            GIT_TIMEOUT,
            &cancel,
        )
    };
    let status = match run(&["status", "--porcelain=v1", "-z", "--untracked-files=all"]) {
        Ok(status) => status,
        Err(error) if error.to_lowercase().contains("not a git repository") => {
            return folder_activity(root);
        }
        Err(_) => return None,
    };
    let changes = git::parse_status(&status).ok()?;
    if changes.truncated || changes.changes.len() > MAX_ENTRIES {
        return None;
    }
    let mut latest = run(&["log", "-1", "--format=%ct"])
        .ok()
        .and_then(|out| String::from_utf8(out).ok())
        .and_then(|text| text.trim().parse::<u64>().ok())
        .map(|secs| UNIX_EPOCH + Duration::from_secs(secs));
    for change in &changes.changes {
        let relative = Path::new(&change.path);
        if relative.components().any(|part| match part {
            Component::Normal(name) => INTERNAL.iter().any(|internal| name == *internal),
            // Git reports paths inside the repository; anything else is skipped.
            _ => true,
        }) {
            continue;
        }
        // A deletion or rename changes its nearest surviving parent.
        // A deleted entry counts by its nearest remaining folder, the root
        // itself when nothing of its path is left.
        let mut path = Some(relative);
        while let Some(candidate) = path {
            if let Ok(metadata) = fs::symlink_metadata(root.join(candidate)) {
                latest = latest.max(changed_at(&metadata));
                break;
            }
            path = candidate.parent();
        }
    }
    latest
}

/// `readGitRemotes` for `readWorkspacePuppyoneRemoteMetadata`: every fetch
/// and push URL. `None` when Git could not answer (not "no remotes").
pub fn remote_urls(root: &Path) -> Option<Vec<String>> {
    let cancel = AtomicBool::new(false);
    let out = match process::run(
        git::git_executable(),
        &["remote", "-v"],
        root,
        None,
        GIT_TIMEOUT,
        &cancel,
    ) {
        Ok(out) => out,
        Err(error) if error.to_lowercase().contains("not a git repository") => {
            return Some(vec![]);
        }
        Err(_) => return None,
    };
    let text = String::from_utf8(out).ok()?;
    let mut urls: Vec<String> = text
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1).map(str::to_owned))
        .collect();
    urls.dedup();
    Some(urls)
}

/// `readFolderActivity`: the newest file modification time.
fn folder_activity(root: &Path) -> Option<SystemTime> {
    let mut visited = 0;
    let mut latest = None;
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).ok()? {
            let entry = entry.ok()?;
            visited += 1;
            if visited > MAX_ENTRIES {
                return None;
            }
            let name = entry.file_name();
            if INTERNAL.iter().any(|internal| name == *internal) {
                continue;
            }
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                latest = latest.max(entry.metadata().ok()?.modified().ok());
            }
        }
    }
    latest
}

/// The later of a path's modification and status-change times.
fn changed_at(metadata: &fs::Metadata) -> Option<SystemTime> {
    let modified = metadata.modified().ok();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let changed = u64::try_from(metadata.ctime())
            .ok()
            .map(|secs| UNIX_EPOCH + Duration::new(secs, metadata.ctime_nsec() as u32));
        modified.max(changed)
    }
    #[cfg(not(unix))]
    modified
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/project_activity.rs"]
mod integration_tests;
