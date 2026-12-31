//! One computer's files and saved versions, read the way desktop reads them.
//!
//! - Files come live from the computer's Cloud Workspace. Opening them is an
//!   explicit open, like opening the project on desktop: it may wake the
//!   computer (`CloudProject::open`), and the stages it reports are desktop's
//!   ("Starting workspace…", "Preparing files…"). Listings hide what the
//!   desktop Explorer hides; a file's kind comes from the shared format registry.
//! - Saved versions come from the Control Plane's history (`history.rs`), as the
//!   desktop History sidebar reads them, without waking any compute.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use po_client::application::account::wake_policy::{ComputePlaneSnapshot, WakeReason, decide_wake};
use po_client::application::workspace::Workspace;
use po_client::application::workspace::files_browser;
use po_client::cloud_access::account::{Cancellation, model::Binding};
use po_client::application::computers::cloud::project::CloudProject;
use po_client::cloud_access::{history, opening};
use po_contracts::formats;
use po_contracts::model::{DEFAULT_EXCLUDE_PATTERNS, Visibility};
use po_platform::localization::t;

use crate::{Change, MachineTarget, MobileError, Shared};

/// Biggest image or PDF the phone shows inline.
const MAX_PREVIEW_BYTES: u64 = 25 * 1024 * 1024;

#[derive(uniffi::Enum, Clone, Debug, Default, PartialEq, Eq)]
pub enum FilesState {
    #[default]
    Closed,
    /// `stage`: desktop's opening line for the current phase.
    Opening {
        stage: String,
    },
    Ready,
    Failed {
        message: String,
    },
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
    Text {
        text: String,
        kind: String,
        language: Option<String>,
    },
    /// Images and PDFs.
    Bytes {
        bytes: Vec<u8>,
        mime: String,
        kind: String,
    },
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
struct Slot {
    state: FilesState,
    workspace: Option<Arc<Workspace>>,
    cancel: Option<Cancellation>,
    run: u64,
    history: Option<history::History>,
}

#[derive(Default)]
pub(crate) struct Sessions {
    login: Option<Binding>,
    slots: HashMap<MachineTarget, Slot>,
    next_run: u64,
}

// Broker changes can precede the UI account event. Gate every lookup, including
// saved versions and screen targets. Releasing leases may call back into the
// bridge, so drain the old login under the lock and revoke after unlocking.
fn sessions(shared: &Shared) -> std::sync::MutexGuard<'_, Sessions> {
    loop {
        let mut files = shared.files.lock().unwrap();
        let login = shared.broker.signed_in_binding().filter(|_| shared.directories().cloud());
        if files.login == login {
            return files;
        }
        files.login = login;
        let old = std::mem::take(&mut files.slots);
        drop(files);
        for (target, slot) in old {
            if let Some(cancel) = slot.cancel {
                cancel.cancel();
            }
            if let Some(w) = slot.workspace {
                w.revoke();
            }
            shared.events.changed(Change::Files { computer_id: target.id });
        }
    }
}

pub(crate) fn directory_changed(shared: &Shared, binding: &Binding) {
    let old = {
        let mut all = sessions(shared);
        if all.login.as_ref() != Some(binding) { return; }
        let p = shared.places();
        if !p.belongs_to(binding) { return; }
        let removed: Vec<_> = all.slots.keys().filter(|target| !p.contains_project(target)).cloned().collect();
        removed.into_iter().filter_map(|target| all.slots.remove_entry(&target)).collect::<Vec<_>>()
    };
    for (target, slot) in old {
        if let Some(cancel) = slot.cancel { cancel.cancel(); }
        if let Some(workspace) = slot.workspace { workspace.revoke(); }
        shared.events.changed(Change::Files { computer_id: target.id });
    }
}

pub(crate) fn account_changed(shared: &Shared) {
    // A request may already have opened the new login. Keep that workspace.
    drop(sessions(shared));
}

pub(crate) fn state(shared: &Shared, target: &MachineTarget) -> FilesState {
    let all = sessions(shared);
    if !shared.places().contains_project(target) { return FilesState::Closed; }
    all.slots
        .get(target)
        .map(|s| s.state.clone())
        .unwrap_or_default()
}

/// Opens the computer's files when core's wake policy permits waking for
/// `reason` (`None` = read-only browsing never wakes a sleeping computer).
pub(crate) fn open(shared: &Arc<Shared>, target: MachineTarget, reason: Option<WakeReason>, again: bool) {
    let Some(binding) = shared.broker.signed_in_binding() else {
        return;
    };
    open_for(shared, &binding, target, reason, again);
}

/// A queued screen retry cannot wake the same project under the next login.
pub(crate) fn open_for(
    shared: &Arc<Shared>,
    owner: &Binding,
    target: MachineTarget,
    reason: Option<WakeReason>,
    again: bool,
) {
    let (binding, run, cancel, old) = {
        let mut all = sessions(shared);
        let Some(binding) = all.login.clone().filter(|current| current == owner) else {
            return;
        };
        let Some(cancel) = shared.selected_project(owner, &target) else { return; };
        all.next_run += 1;
        let next_run = all.next_run;
        let slot = all.slots.entry(target.clone()).or_default();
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
        let old = slot.workspace.take();
        slot.run = next_run;
        slot.state = FilesState::Opening {
            stage: stage(opening::Phase::Checking),
        };
        slot.cancel = Some(cancel.clone());
        (binding, slot.run, cancel, old)
    };
    if let Some(old) = old {
        old.revoke();
    }
    shared.events.changed(Change::Files {
        computer_id: target.id.clone(),
    });
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let progress = {
            let s = s.clone();
            let target = target.clone();
            let binding = binding.clone();
            move |phase: opening::Phase| {
                if set(
                    &s,
                    &binding,
                    &target,
                    run,
                    FilesState::Opening {
                        stage: stage(phase),
                    },
                ) {
                    s.events.changed(Change::Files {
                        computer_id: target.id.clone(),
                    });
                }
            }
        };
        let result = CloudProject::new(
            s.broker.clone(), binding.clone(), target.id.clone(), cancel.clone(),
        ).open(progress);
        if cancel.check().is_err() {
            return;
        }
        let (state, workspace) = match result.map(|prepared| prepared.into_parts()) {
            Ok(Ok((workspace, _root))) => (FilesState::Ready, Some(workspace)),
            Ok(Err(error)) => (
                FilesState::Failed {
                    message: error.to_string(),
                },
                None,
            ),
            Err(failure) => (
                FilesState::Failed {
                    message: t(&format!("cloud.message.{}", failure.code)).to_owned(),
                },
                None,
            ),
        };
        let mut all = sessions(&s);
        let same_login = all.login.as_ref() == Some(&binding);
        let Some(slot) = all
            .slots
            .get_mut(&target)
            .filter(|slot| same_login && slot.run == run && cancel.check().is_ok())
        else {
            drop(all);
            if let Some(w) = workspace {
                w.revoke();
            }
            return;
        };
        slot.state = state;
        slot.workspace = workspace;
        slot.cancel = None;
        drop(all);
        s.events.changed(Change::Files { computer_id: target.id });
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
fn set(shared: &Shared, login: &Binding, target: &MachineTarget, run: u64, state: FilesState) -> bool {
    let mut all = sessions(shared);
    if all.login.as_ref() != Some(login) || !shared.places().contains_project(target) {
        return false;
    }
    match all.slots.get_mut(target) {
        Some(slot) if slot.run == run && slot.state != state => {
            slot.state = state;
            true
        }
        _ => false,
    }
}

/// The open workspace, for what else it carries (the screen).
pub(crate) fn workspace_handle(shared: &Shared, target: &MachineTarget) -> Option<Arc<Workspace>> {
    let all = sessions(shared);
    if !shared.places().contains_project(target) { return None; }
    all.slots.get(target).and_then(|slot| slot.workspace.clone())
}

// The provider may block. Discard an old result even if the same project
// has already reopened under a fresh lease by the time it finishes.
fn with_workspace<T>(
    shared: &Shared,
    target: &MachineTarget,
    work: impl FnOnce(&Workspace) -> Result<T, MobileError>,
) -> Result<T, MobileError> {
    let closed = || MobileError::Failed {
        reason: "The computer's files aren't open.".into(),
    };
    let ws = workspace_handle(shared, target).ok_or_else(closed)?;
    let result = work(&ws);
    if !workspace_handle(shared, target).is_some_and(|current| Arc::ptr_eq(&current, &ws)) {
        return Err(closed());
    }
    if ws.lost() {
        return Err(failed(shared, target, &ws, closed()));
    }
    result.map_err(|e| failed(shared, target, &ws, e))
}

/// A read failed: when the workspace itself is gone (moved, replaced,
/// signed out) the computer's files close, so the app opens them again.
pub(crate) fn failed(
    shared: &Shared,
    target: &MachineTarget,
    ws: &Workspace,
    error: impl std::fmt::Display,
) -> MobileError {
    if ws.lost() {
        let mut all = sessions(shared);
        if let Some(slot) = all.slots.get_mut(target).filter(|slot| {
            slot.workspace
                .as_deref()
                .is_some_and(|current| std::ptr::eq(current, ws))
        }) {
            slot.workspace = None;
            slot.state = FilesState::Closed;
        }
        drop(all);
        shared.events.changed(Change::Files {
            computer_id: target.id.clone(),
        });
    }
    MobileError::Failed {
        reason: error.to_string(),
    }
}

/// One folder, as the desktop Explorer shows it: hidden entries left out,
/// folders first, then by name.
pub(crate) fn list(shared: &Shared, target: &MachineTarget, path: &str) -> Result<Vec<FileEntry>, MobileError> {
    with_workspace(shared, target, |ws| list_workspace(ws, path))
}

pub(crate) fn list_workspace(ws: &Workspace, path: &str) -> Result<Vec<FileEntry>, MobileError> {
    let nodes = ws.list(Path::new(path)).map_err(|e| MobileError::Failed {
        reason: e.to_string(),
    })?;
    let visibility = Visibility {
        show_hidden: false,
        patterns: DEFAULT_EXCLUDE_PATTERNS
            .iter()
            .map(|p| (*p).to_owned())
            .collect(),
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

/// The same registry as directory rows, including compound extensions and
/// names without suffixes. This presentation hint grants no preview or edit.
#[uniffi::export]
pub fn file_display_kind(name: &str) -> String {
    formats::of(name).semantic_kind().to_owned()
}

fn entry_from_node(n: po_contracts::model::Node, today: &str, yesterday: &str) -> FileEntry {
    let size_text = if n.folder {
        String::new()
    } else {
        n.size
            .map(files_browser::format_byte_size)
            .unwrap_or_default()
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
        kind: if n.folder {
            "folder".into()
        } else {
            file_display_kind(&n.name)
        },
        folder: n.folder,
        size: n.size,
        size_text,
        modified_ms: n.modified_ms,
        modified_text,
        empty: n.empty,
        name: n.name,
    }
}

pub(crate) fn read(shared: &Shared, target: &MachineTarget, path: &str) -> Result<FileContent, MobileError> {
    with_workspace(shared, target, |ws| read_workspace(ws, path))
}

pub(crate) fn read_workspace(ws: &Workspace, path: &str) -> Result<FileContent, MobileError> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let format = formats::of(name);
    let kind = format.semantic_kind().to_owned();
    match kind.as_str() {
        "image" | "pdf" => {
            let resource = ws
                .resource(Path::new(path))
                .map_err(|e| MobileError::Failed {
                    reason: e.to_string(),
                })?;
            let bytes = resource
                .bytes(MAX_PREVIEW_BYTES)
                .ok_or_else(|| MobileError::Failed {
                    reason: "Too big to show on the phone.".into(),
                })?;
            let mime = formats::preferred_mime(name)
                .unwrap_or("application/octet-stream")
                .to_owned();
            Ok(FileContent::Bytes { bytes, mime, kind })
        }
        _ if format.is_text_like() || kind == "html" || !format.is_known() => {
            let document = ws.read(Path::new(path)).map_err(|e| MobileError::Failed {
                reason: e.to_string(),
            })?;
            Ok(FileContent::Text {
                text: document.text,
                language: format.monaco_language.clone(),
                kind,
            })
        }
        _ => Ok(FileContent::NoPreview { kind }),
    }
}

// MARK: saved versions

fn history_failure(error: history::Failure, label: &str, invalid: &str) -> MobileError {
    let reason = match error {
        history::Failure::Auth(e) => format!("{e:?}"),
        history::Failure::Invalid(history::Invalid::Project) => invalid.to_owned(),
        history::Failure::Invalid(e) => format!("{label}: {e:?}"),
    };
    MobileError::Failed { reason }
}

/// Capture both identities before dispatching the worker. A directory
/// withdrawal ends this read even if the same project immediately returns.
pub(crate) fn history_project(shared: &Shared, target: &MachineTarget) -> Result<CloudProject, MobileError> {
    let binding = sessions(shared).login.clone().ok_or_else(|| MobileError::Failed {
        reason: "Signed out.".into(),
    })?;
    let lease = shared.selected_project(&binding, target).ok_or_else(history_expired)?;
    Ok(CloudProject::new(shared.broker.clone(), binding, target.id.clone(), lease))
}

fn history_expired() -> MobileError {
    MobileError::Failed { reason: "Computer access changed.".into() }
}

fn check_history(all: &Sessions, project: &CloudProject, id: &str) -> Result<(), MobileError> {
    if all.login.as_ref().is_some_and(|login| project.matches(login, id)) {
        Ok(())
    } else {
        Err(history_expired())
    }
}

#[cfg(test)]
fn versions(shared: &Shared, target: &MachineTarget, more: bool) -> Result<VersionList, MobileError> {
    versions_for(shared, target, more, history_project(shared, target)?)
}

/// The first page of saved versions, or the next one when requested.
pub(crate) fn versions_for(
    shared: &Shared, target: &MachineTarget, more: bool, project: CloudProject,
) -> Result<VersionList, MobileError> {
    let current = {
        let all = sessions(shared);
        check_history(&all, &project, &target.id)?;
        all
            .slots
            .get(target)
            .and_then(|s| s.history.as_ref())
            .filter(|h| more && h.more())
            .cloned()
    };
    let merged = project.history(current.as_ref())
        .map_err(|e| history_failure(e, "History", "Invalid computer."))?;
    let list = version_list(&merged);
    let mut all = sessions(shared);
    check_history(&all, &project, &target.id)?;
    all.slots.entry(target.clone()).or_default().history = Some(merged);
    Ok(list)
}

#[cfg(test)]
fn version(shared: &Shared, target: &MachineTarget, version_id: &str) -> Result<VersionInfo, MobileError> {
    version_for(shared, target, version_id, history_project(shared, target)?)
}

/// One saved version with the files it changed.
pub(crate) fn version_for(
    shared: &Shared, target: &MachineTarget, version_id: &str, project: CloudProject,
) -> Result<VersionInfo, MobileError> {
    check_history(&sessions(shared), &project, &target.id)?;
    let commit = project.version(version_id)
        .map_err(|e| history_failure(e, "Version", "Invalid version."))?;
    let mut all = sessions(shared);
    check_history(&all, &project, &target.id)?;
    let history = all.slots.get_mut(target).and_then(|s| s.history.as_mut());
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
        versions: h
            .commits
            .iter()
            .map(|c| version_info(c, &labels, h.head.as_deref()))
            .collect(),
        has_more: h.more(),
        total: h.total,
    }
}

fn version_info(
    c: &history::Commit,
    labels: &HashMap<String, Vec<history::Label>>,
    head: Option<&str>,
) -> VersionInfo {
    let mine = labels.get(&c.id);
    VersionInfo {
        id: c.id.clone(),
        message: c
            .message
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned(),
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
        labels: mine
            .map(|ls| ls.iter().map(|l| l.name.clone()).collect())
            .unwrap_or_default(),
        current: head == Some(c.id.as_str()) || mine.is_some_and(|ls| ls.iter().any(|l| l.current)),
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/workspace/unit/po_mobile/files.rs"]
mod unit_tests;

#[cfg(test)]
pub(super) fn install_fixture(shared: &Shared, ws: Arc<Workspace>) -> MachineTarget {
    let target = shared.places().admit_fixture("project");
    sessions(shared).slots.insert(
        target.clone(),
        Slot {
            state: FilesState::Ready,
            workspace: Some(ws),
            ..Default::default()
        },
    );
    target
}
