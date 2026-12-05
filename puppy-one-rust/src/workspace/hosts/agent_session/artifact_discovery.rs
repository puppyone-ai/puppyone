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
use std::time::UNIX_EPOCH;

const MAX_SCAN_DEPTH: usize = 6;
const MAX_SCAN_ENTRIES: usize = 8_000;
const MAX_DISCOVERED_ARTIFACTS: usize = 8;
const MAX_HTML_TITLE_SNIFF_BYTES: usize = 16 * 1024;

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
}

impl WorkspaceArtifactSnapshot {
    /// Scans `root` with strict depth/entry bounds, recording only real files
    /// whose [`crate::agent::contract::session_port::ArtifactPolicy`] opts into
    /// `auto_surface_from_fs_diff`.
    pub fn capture(root: &Path) -> Self {
        let mut snapshot = Self {
            root: root.to_path_buf(),
            entries: HashMap::new(),
        };
        if !root.is_dir() {
            return snapshot;
        }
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
    let mut changed: Vec<(&String, FileStamp)> = after
        .entries
        .iter()
        .filter(|(rel, stamp)| {
            !excluded_paths.contains(rel.as_str())
                && before.entries.get(rel.as_str()) != Some(*stamp)
        })
        .map(|(rel, stamp)| (rel, *stamp))
        .collect();

    // Newest modified first, then deterministic path ordering.
    changed.sort_by(|(pa, sa), (pb, sb)| {
        sb.modified_ns
            .cmp(&sa.modified_ns)
            .then_with(|| pa.cmp(pb))
    });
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
