//! One computer's files and saved versions, read the way desktop reads them.
//!
//! - Files come live from the computer's Cloud Workspace. Opening them is an
//!   explicit open, like opening the project on desktop: it may wake the
//!   computer (`opening::prepare`), and the stages it reports are desktop's
//!   ("Starting workspace…", "Preparing files…"). Listings hide what the
//!   desktop Explorer hides; a file's kind comes from the shared format registry.
//! - Saved versions come from the Control Plane's history (`history.rs`), as the
//!   desktop History sidebar reads them, without waking any compute.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use po_contracts::formats;
use po_contracts::model::{DEFAULT_EXCLUDE_PATTERNS, Visibility};
use po_platform::localization::t;
use po_client::features::cloud::wake_policy::{
    ComputePlaneSnapshot, WakeReason, decide_wake,
};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::Workspace;
use po_workspace::workspace::cloud::{Target, history, opening};
use po_workspace::workspace::files_browser;

use crate::{Change, MobileError, Shared};

/// Biggest image or PDF the phone shows inline.
const MAX_PREVIEW_BYTES: u64 = 25 * 1024 * 1024;

#[derive(uniffi::Enum, Clone, Debug, Default, PartialEq, Eq)]
pub enum FilesState {
    #[default]
    Closed,
    /// `stage`: desktop's opening line for the current phase.
    Opening { stage: String },
    Ready,
    Failed { message: String },
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct FileEntry {
    /// Relative to the computer's root, `/`-separated.
    pub path: String,
    pub name: String,
    pub folder: bool,
    /// `folder`, or the format registry's kind: `markdown`, `html`, `image`,
    /// `pdf`, `code`, `text`, `spreadsheet`, `archive`, …
    pub kind: String,
    pub size: Option<u64>,
    /// Preformatted Finder-style file size (`"42 KB"`, `"1.4 MB"`), empty for folders.
    pub size_text: String,
    pub modified_ms: Option<i64>,
    /// Preformatted Finder-style modified timestamp (`"Today 10:42"`, `"Yesterday"`, `"Nov 3"`, `"2025-08-19"`), empty for folders.
    pub modified_text: String,
    /// For a folder: known to be empty.
    pub empty: Option<bool>,
}

#[derive(uniffi::Enum, Clone, Debug)]
pub enum FileContent {
    /// Text the phone draws itself: `kind` as in [`FileEntry`];
    /// `language` is the editor's language id for code.
    Text { text: String, kind: String, language: Option<String> },
    /// Images and PDFs.
    Bytes { bytes: Vec<u8>, mime: String, kind: String },
    /// Nothing the phone can show (archives, audio, apps, …).
    NoPreview { kind: String },
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ChangedFile {
    pub path: String,
    pub kind: ChangeKind,
}

/// One saved version (a commit in the Project's history).
#[derive(uniffi::Record, Clone, Debug)]
pub struct VersionInfo {
    pub id: String,
    pub message: String,
    /// Who saved it (a person or an Agent), as the server names them.
    pub who: String,
    /// RFC 3339.
    pub created_at: Option<String>,
    /// Empty until the version itself is read ([`crate::Mobile::version`]).
    pub changes: Vec<ChangedFile>,
    pub changes_loaded: bool,
    /// Branch and tag names pointing here.
    pub labels: Vec<String>,
    /// The version the computer is on now.
    pub current: bool,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct VersionList {
    pub versions: Vec<VersionInfo>,
    pub has_more: bool,
    pub total: u64,
}

#[derive(Default)]
pub(crate) struct Slot {
    state: FilesState,
    workspace: Option<Arc<Workspace>>,
    cancel: Option<Cancellation>,
    run: u64,
    history: Option<history::History>,
}

pub(crate) fn state(shared: &Shared, id: &str) -> FilesState {
    shared.files.lock().unwrap().get(id).map(|s| s.state.clone()).unwrap_or_default()
}

/// Opens the computer's files when core's wake policy permits waking for
/// `reason` (`None` = read-only browsing never wakes a sleeping computer).
pub(crate) fn open(shared: &Arc<Shared>, id: String, reason: Option<WakeReason>, again: bool) {
    let Some(binding) = shared.broker.signed_in_binding() else { return };
    let (run, cancel) = {
        let mut all = shared.files.lock().unwrap();
        let slot = all.entry(id.clone()).or_default();
        let open = slot.workspace.as_ref().is_some_and(|w| !w.lost());
        let workspace_warm = open && !again;
        match slot.state {
            FilesState::Opening { .. } => return,
            FilesState::Ready if workspace_warm => return,
            _ => {}
        }
        let decision = decide_wake(
            reason,
            ComputePlaneSnapshot {
                compute_live: workspace_warm,
                workspace_warm,
                compute_surface_visible: false,
                files_primary: false,
            },
        );
        if !decision.wakes_compute() {
            return;
        }
        if let Some(cancel) = slot.cancel.take() {
            cancel.cancel();
        }
        if let Some(old) = slot.workspace.take() {
            old.revoke();
        }
        slot.run += 1;
        slot.state = FilesState::Opening { stage: stage(opening::Phase::Checking) };
        let cancel = Cancellation::default();
        slot.cancel = Some(cancel.clone());
        (slot.run, cancel)
    };
    shared.events.changed(Change::Files { computer_id: id.clone() });
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let progress = {
            let s = s.clone();
            let id = id.clone();
            move |phase: opening::Phase| {
                if set(&s, &id, run, FilesState::Opening { stage: stage(phase) }) {
                    s.events.changed(Change::Files { computer_id: id.clone() });
                }
            }
        };
        let result = opening::prepare(
            s.broker.clone(),
            binding,
            Target::ProjectRoot { project_id: id.clone() },
            &cancel,
            false,
            progress,
        );
        if cancel.check().is_err() {
            return;
        }
        let (state, workspace) = match result.map(|prepared| prepared.into_parts()) {
            Ok(Ok((workspace, _root))) => (FilesState::Ready, Some(workspace)),
            Ok(Err(error)) => (FilesState::Failed { message: error.to_string() }, None),
            Err(failure) => (FilesState::Failed { message: t(&format!("cloud.message.{}", failure.code)).to_owned() }, None),
        };
        let mut all = s.files.lock().unwrap();
        let Some(slot) = all.get_mut(&id).filter(|slot| slot.run == run) else {
            if let Some(w) = workspace {
                w.revoke();
            }
            return;
        };
        slot.state = state;
        slot.workspace = workspace;
        slot.cancel = None;
        drop(all);
        s.events.changed(Change::Files { computer_id: id });
    });
}

fn stage(phase: opening::Phase) -> String {
    t(match phase {
        opening::Phase::Checking | opening::Phase::Connecting => "cloud.loading.startingWorkspace",
        opening::Phase::Files => "cloud.loading.files",
    })
    .to_owned()
}

/// Sets the slot's state if `run` is still its current opening.
fn set(shared: &Shared, id: &str, run: u64, state: FilesState) -> bool {
    let mut all = shared.files.lock().unwrap();
    match all.get_mut(id) {
        Some(slot) if slot.run == run && slot.state != state => {
            slot.state = state;
            true
        }
        _ => false,
    }
}

/// Signed out: every open computer closes.
pub(crate) fn clear(shared: &Shared) {
    let slots: Vec<(String, Slot)> = shared.files.lock().unwrap().drain().collect();
    for (id, slot) in slots {
        if let Some(cancel) = slot.cancel {
            cancel.cancel();
        }
        if let Some(w) = slot.workspace {
            w.revoke();
        }
        shared.events.changed(Change::Files { computer_id: id });
    }
}

/// The open workspace, for what else it carries (the screen).
pub(crate) fn workspace_handle(shared: &Shared, id: &str) -> Option<Arc<Workspace>> {
    shared.files.lock().unwrap().get(id).and_then(|slot| slot.workspace.clone())
}

fn workspace(shared: &Shared, id: &str) -> Result<Arc<Workspace>, MobileError> {
    let all = shared.files.lock().unwrap();
    all.get(id)
        .and_then(|slot| slot.workspace.clone())
        .ok_or_else(|| MobileError::Failed { reason: "The computer's files aren't open.".into() })
}

/// A read failed: when the workspace itself is gone (moved, replaced,
/// signed out) the computer's files close, so the app opens them again.
fn failed(shared: &Shared, id: &str, ws: &Workspace, error: impl std::fmt::Display) -> MobileError {
    if ws.lost() {
        let mut all = shared.files.lock().unwrap();
        if let Some(slot) = all.get_mut(id) {
            slot.workspace = None;
            slot.state = FilesState::Closed;
        }
        drop(all);
        shared.events.changed(Change::Files { computer_id: id.to_owned() });
    }
    MobileError::Failed { reason: error.to_string() }
}

/// One folder, as the desktop Explorer shows it: hidden entries left out,
/// folders first, then by name.
pub(crate) fn list(shared: &Shared, id: &str, path: &str) -> Result<Vec<FileEntry>, MobileError> {
    let ws = workspace(shared, id)?;
    let nodes = ws.list(Path::new(path)).map_err(|e| failed(shared, id, &ws, e))?;
    let visibility = Visibility {
        show_hidden: false,
        patterns: DEFAULT_EXCLUDE_PATTERNS.iter().map(|p| (*p).to_owned()).collect(),
    };
    let today = t("ade.files.today");
    let yesterday = t("ade.files.yesterday");
    let mut rows: Vec<FileEntry> = nodes
        .into_iter()
        .filter(|n| !visibility.excluded(&n.path))
        .map(|n| entry_from_node(n, today, yesterday))
        .collect();
    rows.sort_by(|a, b| {
        b.folder
            .cmp(&a.folder)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(rows)
}

fn entry_from_node(n: po_contracts::model::Node, today: &str, yesterday: &str) -> FileEntry {
    let size_text = if n.folder {
        String::new()
    } else {
        n.size.map(files_browser::format_byte_size).unwrap_or_default()
    };
    let modified_text = if n.folder {
        String::new()
    } else {
        n.modified_ms
            .map(|ms| files_browser::format_modified_date_now(ms, today, yesterday))
            .unwrap_or_default()
    };
    FileEntry {
        path: files_browser::selector_path(&n.path),
        kind: if n.folder { "folder".into() } else { formats::of(&n.name).semantic_kind().to_owned() },
        folder: n.folder,
        size: n.size,
        size_text,
        modified_ms: n.modified_ms,
        modified_text,
        empty: n.empty,
        name: n.name,
    }
}

pub(crate) fn read(shared: &Shared, id: &str, path: &str) -> Result<FileContent, MobileError> {
    let ws = workspace(shared, id)?;
    let name = path.rsplit('/').next().unwrap_or(path);
    let format = formats::of(name);
    let kind = format.semantic_kind().to_owned();
    match kind.as_str() {
        "image" | "pdf" => {
            let resource = ws.resource(Path::new(path)).map_err(|e| failed(shared, id, &ws, e))?;
            let bytes = resource
                .bytes(MAX_PREVIEW_BYTES)
                .ok_or_else(|| MobileError::Failed { reason: "Too big to show on the phone.".into() })?;
            let mime = formats::preferred_mime(name).unwrap_or("application/octet-stream").to_owned();
            Ok(FileContent::Bytes { bytes, mime, kind })
        }
        _ if format.is_text_like() || kind == "html" || !format.is_known() => {
            let document = ws.read(Path::new(path)).map_err(|e| failed(shared, id, &ws, e))?;
            Ok(FileContent::Text { text: document.text, language: format.monaco_language.clone(), kind })
        }
        _ => Ok(FileContent::NoPreview { kind }),
    }
}

// MARK: saved versions

/// The first page of saved versions, or the next one when `more`.
pub(crate) fn versions(shared: &Shared, id: &str, more: bool) -> Result<VersionList, MobileError> {
    let binding = shared
        .broker
        .signed_in_binding()
        .ok_or_else(|| MobileError::Failed { reason: "Signed out.".into() })?;
    let current = if more {
        shared.files.lock().unwrap().get(id).and_then(|s| s.history.clone()).filter(|h| h.more())
    } else {
        None
    };
    let cursor = current.as_ref().and_then(|h| h.next_cursor.clone());
    let request = history::page_request(id, cursor.as_deref())
        .ok_or_else(|| MobileError::Failed { reason: "Invalid computer.".into() })?;
    let raw = shared.broker.request(&binding, &request).map_err(|e| MobileError::Failed { reason: format!("{e:?}") })?;
    let page = history::parse_page(&raw, id, cursor.is_some())
        .map_err(|e| MobileError::Failed { reason: format!("History: {e:?}") })?;
    // A page from another snapshot starts the list again.
    let merged = match current {
        Some(current) => history::merge(&current, page.clone()).unwrap_or(page),
        None => page,
    };
    let list = version_list(&merged);
    shared.files.lock().unwrap().entry(id.to_owned()).or_default().history = Some(merged);
    Ok(list)
}

/// One saved version with the files it changed.
pub(crate) fn version(shared: &Shared, id: &str, version_id: &str) -> Result<VersionInfo, MobileError> {
    let binding = shared
        .broker
        .signed_in_binding()
        .ok_or_else(|| MobileError::Failed { reason: "Signed out.".into() })?;
    let request = history::detail_request(id, version_id)
        .ok_or_else(|| MobileError::Failed { reason: "Invalid version.".into() })?;
    let raw = shared.broker.request(&binding, &request).map_err(|e| MobileError::Failed { reason: format!("{e:?}") })?;
    let commit = history::parse_detail(&raw, version_id)
        .map_err(|e| MobileError::Failed { reason: format!("Version: {e:?}") })?;
    let mut all = shared.files.lock().unwrap();
    let history = all.get_mut(id).and_then(|s| s.history.as_mut());
    let (labels, head) = match history {
        Some(h) => {
            if let Some(known) = h.commits.iter_mut().find(|c| c.id == commit.id) {
                *known = commit.clone();
            }
            (history::labels(h), h.head.clone())
        }
        None => (HashMap::new(), None),
    };
    Ok(version_info(&commit, &labels, head.as_deref()))
}

fn version_list(h: &history::History) -> VersionList {
    let labels = history::labels(h);
    VersionList {
        versions: h.commits.iter().map(|c| version_info(c, &labels, h.head.as_deref())).collect(),
        has_more: h.more(),
        total: h.total,
    }
}

fn version_info(c: &history::Commit, labels: &HashMap<String, Vec<history::Label>>, head: Option<&str>) -> VersionInfo {
    let mine = labels.get(&c.id);
    VersionInfo {
        id: c.id.clone(),
        message: c.message.lines().next().unwrap_or_default().trim().to_owned(),
        who: c.who.clone(),
        created_at: c.created_at.clone(),
        changes: c
            .changes
            .iter()
            .map(|ch| ChangedFile {
                path: ch.path.clone(),
                kind: match ch.kind {
                    history::ChangeKind::Added => ChangeKind::Added,
                    history::ChangeKind::Modified => ChangeKind::Modified,
                    history::ChangeKind::Deleted => ChangeKind::Deleted,
                },
            })
            .collect(),
        changes_loaded: c.changes_loaded,
        labels: mine.map(|ls| ls.iter().map(|l| l.name.clone()).collect()).unwrap_or_default(),
        current: head == Some(c.id.as_str()) || mine.is_some_and(|ls| ls.iter().any(|l| l.current)),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn entry_formatting_uses_core_files_browser_formatters() {
        let file = entry_from_node(
            po_contracts::model::Node {
                name: "report.md".into(),
                folder: false,
                path: PathBuf::from("docs\\report.md"),
                size: Some(43_008),
                modified_ms: Some(1_755_594_000_000), // 2025-08-19
                ..Default::default()
            },
            "Today",
            "Yesterday",
        );
        assert_eq!(file.path, "docs/report.md");
        assert_eq!(file.kind, "markdown");
        assert_eq!(file.size_text, "42 KB");
        assert!(file.modified_text.starts_with("2025-08-1"));

        let folder = entry_from_node(
            po_contracts::model::Node {
                name: "empty".into(),
                folder: true,
                path: PathBuf::from("empty"),
                size: Some(4096),
                modified_ms: Some(1_755_594_000_000),
                empty: Some(true),
                ..Default::default()
            },
            "Today",
            "Yesterday",
        );
        assert_eq!(folder.size_text, "");
        assert_eq!(folder.modified_text, "");
        assert_eq!(folder.empty, Some(true));
    }
}
