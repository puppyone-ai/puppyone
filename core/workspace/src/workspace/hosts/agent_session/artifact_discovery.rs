//! Turn-level Workspace FS-Diff Artifact Discovery shared by Remote Host
//! (`HostAgentSessionService`) and Local Agent (`po-agent::AgentSessionRuntime`).
//!
//! Captures a fast, bounded snapshot of visual/document/data artifact files
//! before and after an Agent turn so newly created or modified outputs (`.html`,
//! `.png`, `.svg`, `.pdf`, `.csv`, `.mp4`, `.excalidraw`, etc.) are reliably
//! discovered **regardless of how the Agent wrote them** (`write`, `cat <<EOF`,
//! `tee`, Python scripts, `ffmpeg`, or MCP tools) — while strictly ignoring
//! source code, build outputs, dependency caches, and symlinks.
use crate::agent::contract::session_port::{
    ArtifactKind, ArtifactSource, RunArtifact, extract_html_title_fast,
    is_ignored_directory_segment, is_ignored_workspace_artifact_path, policy_for_path,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_SCAN_DEPTH: usize = 6;
const MAX_SCAN_ENTRIES: usize = 8_000;
const MAX_DISCOVERED_ARTIFACTS: usize = 8;
const MAX_HTML_TITLE_SNIFF_BYTES: usize = 16 * 1024;

/// Folders in the home folder that macOS guards as the user's personal
/// libraries: reading them makes the system ask for access on the App's
/// behalf (Apple Music, Photos, …) in the middle of a turn.
const PERSONAL_LIBRARIES: [&str; 4] = ["Library", "Music", "Pictures", "Movies"];

/// Whether a turn may walk `root` for new artifacts. Never the home folder
/// or anything above it (a chat on "This Mac" works in the home folder; a
/// walk there reaches every personal folder), never inside a personal
/// library, and never a root that cannot be resolved.
pub fn can_scan(root: &Path) -> bool {
    scannable(root, &crate::platform::paths::home_dir())
}

fn scannable(root: &Path, home: &Path) -> bool {
    if root.as_os_str().is_empty() || home.as_os_str().is_empty() {
        return false;
    }
    let Ok(root) = crate::platform::paths::canonical_user_path(root) else {
        return false;
    };
    // A drive or share root need not contain the user's home (e.g. D:\ vs C:\).
    if root.parent().is_none() || !root.is_dir() {
        return false;
    }
    let Ok(home) = crate::platform::paths::canonical_user_path(home) else {
        return false;
    };
    home.is_dir()
        && !home.starts_with(&root)
        && !PERSONAL_LIBRARIES
            .iter()
            .any(|library| root.starts_with(home.join(library)))
}

/// Content revision stamp recorded for one candidate artifact file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified_ns: u128,
}

impl FileStamp {
    pub fn revision_token(self) -> String {
        format!("{}:{}", self.len, self.modified_ns)
    }
}

/// Bounded pre/post-turn snapshot of candidate auto-surfaced artifact files
/// inside a workspace root.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceArtifactSnapshot {
    root: PathBuf,
    entries: HashMap<String, FileStamp>,
    /// When the state this snapshot records began (ns since the epoch; 0:
    /// unknown). A walk takes time, and the turn may already be writing:
    /// a file changed after this moment belongs to the turn even if the walk
    /// saw it in its new state.
    since_ns: u128,
}

fn now_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

impl WorkspaceArtifactSnapshot {
    /// Scans `root` with strict depth/entry bounds, recording only real files
    /// whose [`crate::agent::contract::session_port::ArtifactPolicy`] opts into
    /// `auto_surface_from_fs_diff`.
    /// A root [`can_scan`] refuses gives an empty snapshot: nothing is read.
    pub fn capture(root: &Path) -> Self {
        let mut snapshot = Self {
            root: root.to_path_buf(),
            entries: HashMap::new(),
            since_ns: now_ns(),
        };
        if !can_scan(root) {
            return snapshot;
        }
        #[cfg(any(test, feature = "test-support"))]
        scan_observer::observe(root);
        let mut visited = 0usize;
        scan_dir(root, "", 0, &mut visited, &mut snapshot.entries);
        snapshot
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &HashMap<String, FileStamp> {
        &self.entries
    }
}

/// A pre-turn snapshot taken on its own thread: starting a turn (and the
/// receipt for it) never waits for the walk.
#[derive(Clone, Debug)]
pub struct PendingArtifactSnapshot {
    root: PathBuf,
    slot: Arc<(Mutex<Option<WorkspaceArtifactSnapshot>>, Condvar)>,
}

impl PendingArtifactSnapshot {
    /// The snapshot records the workspace as of this call, before the
    /// turn can write: whatever changes after it counts as the turn's.
    pub fn start(root: &Path) -> Self {
        let pending = Self {
            root: root.to_path_buf(),
            slot: Arc::default(),
        };
        // A write can beat the background walk. Compare its mtime against
        // the filesystem clock, which can trail wall time on Linux and Windows.
        let since_ns = crate::platform::fs::file_timestamp_now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let fill = move |slot: Arc<(Mutex<Option<WorkspaceArtifactSnapshot>>, Condvar)>,
                         root: PathBuf| {
            let mut snapshot = WorkspaceArtifactSnapshot::capture(&root);
            snapshot.since_ns = since_ns;
            *slot.0.lock().unwrap() = Some(snapshot);
            slot.1.notify_all();
        };
        let (slot, root) = (pending.slot.clone(), pending.root.clone());
        let walked = std::thread::Builder::new()
            .name("turn-artifact-snapshot".into())
            .spawn(move || fill(slot, root));
        if walked.is_err() {
            fill(pending.slot.clone(), pending.root.clone());
        }
        pending
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Keep slow filesystems off the session thread. Both walks and HTML title
    /// reads share one completion budget. Results must precede the terminal
    /// event, so a late worker cannot publish files into a subsequent turn.
    pub fn finish_within(
        self,
        run_id: String,
        excluded: HashSet<String>,
        budget: Duration,
    ) -> Vec<RunArtifact> {
        let deadline = Instant::now() + budget;
        let remaining = move || deadline.saturating_duration_since(Instant::now());
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("turn-artifact-diff".into())
            .spawn(move || {
                let after = WorkspaceArtifactSnapshot::capture(&self.root);
                let (lock, ready) = &*self.slot;
                let (mut slot, _) = ready
                    .wait_timeout_while(lock.lock().unwrap(), remaining(), |s| s.is_none())
                    .unwrap();
                let Some(before) = slot.take() else { return };
                drop(slot);
                if !remaining().is_zero() {
                    let _ = tx.send(diff_turn_artifacts(&before, &after, &run_id, &excluded));
                }
            });
        if worker.is_err() {
            return Vec::new();
        }
        rx.recv_timeout(remaining()).unwrap_or_default()
    }

    /// The snapshot, once the walk is done.
    pub fn wait(self) -> WorkspaceArtifactSnapshot {
        let (lock, done) = &*self.slot;
        let mut slot = lock.lock().unwrap();
        loop {
            if let Some(snapshot) = slot.take() {
                return snapshot;
            }
            slot = done.wait(slot).unwrap();
        }
    }
}

/// Counts the walks of each root and can slow them down, so tests can tell
/// how often a turn walks its workspace and that nothing waits for a walk.
#[cfg(any(test, feature = "test-support"))]
pub mod scan_observer {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{LazyLock, Mutex};
    use std::time::Duration;

    static ROOTS: LazyLock<Mutex<HashMap<PathBuf, (usize, Duration)>>> =
        LazyLock::new(Mutex::default);

    fn key(root: &Path) -> PathBuf {
        crate::platform::paths::canonical_user_path_or_self(root)
    }

    /// Walks of `root` so far.
    pub fn walks(root: &Path) -> usize {
        ROOTS.lock().unwrap().get(&key(root)).map_or(0, |(walks, _)| *walks)
    }

    /// Makes every later walk of `root` take at least `delay`.
    pub fn slow_down(root: &Path, delay: Duration) {
        ROOTS.lock().unwrap().entry(key(root)).or_default().1 = delay;
    }

    pub(super) fn observe(root: &Path) {
        let delay = {
            let mut roots = ROOTS.lock().unwrap();
            let entry = roots.entry(key(root)).or_default();
            entry.0 += 1;
            entry.1
        };
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
    }
}

fn scan_dir(
    dir: &Path,
    prefix: &str,
    depth: usize,
    visited: &mut usize,
    out: &mut HashMap<String, FileStamp>,
) {
    if depth > MAX_SCAN_DEPTH || *visited >= MAX_SCAN_ENTRIES {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        if *visited >= MAX_SCAN_ENTRIES {
            break;
        }
        *visited += 1;
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // Never follow symlinks outside the granted workspace root.
        if file_type.is_symlink() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if file_type.is_dir() {
            if is_ignored_directory_segment(name) {
                continue;
            }
            let next_prefix = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            scan_dir(&entry.path(), &next_prefix, depth + 1, visited, out);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if is_ignored_workspace_artifact_path(&rel) {
            continue;
        }
        let policy = policy_for_path(&rel);
        if !policy.auto_surface_from_fs_diff {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        out.insert(
            rel,
            FileStamp {
                len: meta.len(),
                modified_ns,
            },
        );
    }
}

/// Computes newly created or modified artifact files between `before` and
/// `after`, excluding any workspace-relative paths already explicitly surfaced
/// (e.g. standalone Markdown links or prior structured tool outputs).
pub fn diff_turn_artifacts(
    before: &WorkspaceArtifactSnapshot,
    after: &WorkspaceArtifactSnapshot,
    run_id: &str,
    excluded_paths: &HashSet<String>,
) -> Vec<RunArtifact> {
    // Changed since `before` began: a different stamp, or the same stamp
    // written after the walk set out (the turn was already writing), never
    // a modification time in the future.
    let now = now_ns();
    let written_during_turn = |stamp: &FileStamp| {
        before.since_ns > 0 && (before.since_ns..=now).contains(&stamp.modified_ns)
    };
    let mut changed: Vec<(&String, FileStamp)> = after
        .entries
        .iter()
        .filter(|(rel, stamp)| {
            !excluded_paths.contains(rel.as_str())
                && (before.entries.get(rel.as_str()) != Some(*stamp)
                    || written_during_turn(stamp))
        })
        .map(|(rel, stamp)| (rel, *stamp))
        .collect();

    // Newest modified first, then deterministic path ordering.
    changed
        .sort_by(|(pa, sa), (pb, sb)| sb.modified_ns.cmp(&sa.modified_ns).then_with(|| pa.cmp(pb)));
    changed.truncate(MAX_DISCOVERED_ARTIFACTS);

    let mut artifacts = Vec::with_capacity(changed.len());
    for (rel_path, stamp) in changed {
        let policy = policy_for_path(rel_path);
        let Some(kind) = policy.artifact_kind else {
            continue;
        };
        let basename = rel_path.rsplit('/').next().unwrap_or(rel_path.as_str());
        let title = if kind == ArtifactKind::Html {
            sniff_html_title(&after.root.join(rel_path)).or_else(|| Some(basename.to_owned()))
        } else {
            Some(basename.to_owned())
        };
        artifacts.push(RunArtifact {
            id: format!("{run_id}:fs:{rel_path}"),
            kind,
            title,
            source: ArtifactSource::WorkspacePath {
                relative_path: rel_path.clone(),
            },
            preview_png_base64: None,
            created_by_tool: Some("workspace_fs_diff".into()),
            content_revision: Some(stamp.revision_token()),
        });
    }
    artifacts
}

fn sniff_html_title(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(MAX_HTML_TITLE_SNIFF_BYTES.min(4096));
    file.take(MAX_HTML_TITLE_SNIFF_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let head = String::from_utf8_lossy(&buf);
    extract_html_title_fast(&head)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/hosts/integration/po_workspace/hosts/agent_session/artifact_discovery_tests.rs"]
mod integration_tests;
