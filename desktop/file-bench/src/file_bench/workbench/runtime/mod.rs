//! Retained workspace/document runtimes. Reuses Documents' save coordinator for
//! every Working Copy; focus/layout operations never run its read/save barriers.
//! A document host is retained until an explicit, successfully drained close.
use super::catalog::{Input, Workbench, resource_key};
use crate::{
    documents::{ClientMessage, Documents, ServerMessage, Intent},
    model::Node,
    wake::Wake,
    workspace,
};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    path::PathBuf,
};

mod cloud;
mod drops;
mod navigation;
mod operations;
mod persistence;
mod poll;
mod retention;
pub use drops::StateMut;
#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/integration/po_file_bench/workbench/runtime/tests.rs"]
mod integration_tests;
pub type SlotId = u64;
/// A workbench pane whose file could not be read ([`Runtime::read_failure`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadFailure {
    pub path: PathBuf,
    pub error: String,
    /// The file on this computer, which its default app can open.
    pub local: Option<PathBuf>,
}
/// A hosted Project root in the Cloud (not a local folder, nor another
/// computer's): its lease can end and be renewed by reopening it.
fn in_cloud(ws: &crate::workspace::Workspace) -> bool {
    ws.resource_id(std::path::Path::new(""))
        .is_ok_and(|id| id.storage.as_str().starts_with("puppyone-cloud://"))
}
struct Slot {
    key: String,
    /// The file the slot opens.
    path: PathBuf,
    files: Documents,
    admitted: bool,
    /// Its first read failed: the pane says why (and offers to retry or to
    /// open the file elsewhere) instead of a window dialog.
    failed: bool,
    opening: u64,
    closing: bool,
    reported_error: Option<String>,
    /// Its tab came from the saved layout and its file has not been read
    /// yet: if the file is gone or is not a file, the tab closes quietly;
    /// any other failure shows in its pane. Never a window dialog.
    restored: bool,
    rehydrating: Option<PathBuf>,
    drop_target: Option<drops::Target>,
}
struct Host {
    empty: Documents,
    state: Workbench,
    slots: BTreeMap<SlotId, Slot>,
    hibernated: BTreeMap<String, super::retention::HibernatedSlot>,
    view_states: super::view_state::ViewStateStore,
    /// Most-recently-opened relative file paths (newest first, capped at
    /// [`MAX_RECENT_FILES`]), persisted with workspace metadata so the quiet
    /// empty-editor list and `starting_file` fallback survive closing all tabs.
    recent_files: Vec<PathBuf>,
    rows: Vec<Node>,
    metadata_loaded: bool,
    metadata_value: Option<serde_json::Value>,
    metadata_due: Option<std::time::Instant>,
    pane_lifetimes: BTreeMap<String, u64>,
    pane_serial: u64,
    /// Just entered: once its saved layout is in, a project with no tab to
    /// show opens its starting file ([`Runtime::starting_file`]).
    starting: bool,
}
/// Preserve the reviewed opening code separately from localized diagnostics.
#[derive(Debug)]
pub struct RecoveryError {
    pub message: String,
    pub code: Option<&'static str>,
}

/// Keep the identity of the failed attempt, not the window's latest selection.
pub struct FailedCloudOpen {
    pub attempt: u64,
    pub action_generation: Option<u64>,
    pub authority: crate::documents::AuthorityKey,
    pub project: String,
    pub failure: po_client::cloud_access::opening::Failure,
}

#[derive(Default)]
pub struct Runtime {
    /// Running and unreconciled file operations, and those waiting for an
    /// overlapping one (`ResourceOperationQueue`).
    mutations: Vec<operations::Mutation>,
    queued: std::collections::VecDeque<operations::Queued>,
    pub operation_results: Vec<(String, super::resource_operations::Outcome)>,
    scratch: Documents,
    hosts: BTreeMap<String, Host>,
    active: Option<String>,
    preparing: Option<Documents>,
    /// The local folder `preparing` opens, so its failure names it.
    preparing_root: Option<PathBuf>,
    /// The other computer's folder `preparing` opens.
    preparing_device: Option<String>,
    /// `ProjectNavigationFailure`: a local Project that could not open.
    pub root_failure: Option<(PathBuf, String)>,
    last_cloud_failure: Option<FailedCloudOpen>,
    next_cloud_attempt: u64,
    /// A quiet reopen of the hosted Project shown, whose lease the service
    /// ended ([`Runtime::recover_cloud`]): prepared out of sight.
    recovering: Option<Documents>,
    /// How the last quiet reopen ended (`Err` says why), taken once.
    recovery: Option<Result<(), RecoveryError>>,
    /// A file asked for while the hosted Project shown was reconnecting, or
    /// refused because its lease ended: it opens once the Project is back.
    reopen_file: Option<PathBuf>,
    /// A host was activated: subscribe its hosted documents on next poll.
    resume_cloud: bool,
    serial: u64,
    navigation: u64,
    quitting: bool,
    /// "Close Anyway": the window closes without what could not be saved.
    abandoned: bool,
    /// A file window's documents (`Documents::file_window`).
    pub file_window: bool,
    /// Immutable across failed admission and retry. A generic folder retry
    /// must never replace a single-file grant with project authority.
    bound_file: Option<PathBuf>,
    /// A close that a document could not finish (`finishInterceptedClose`
    /// with a failed flush); the shell asks whether to close anyway.
    pub close_refused: bool,
    storage: Option<crate::platform::editor_state_storage::Storage>,
    draft_journal: Option<crate::platform::draft_journal::DraftJournal>,
    clock: Option<crate::documents::MonotonicClock>,
    pub conflict_copy_created: Option<PathBuf>,
    metadata_inflight: usize,
    pub metadata_suspended: bool,
    pub allow_quit: bool,
    pub error: Option<String>,
    pub tree_update: Option<Vec<Node>>,
    pub children_update: Option<(PathBuf, workspace::Result<Vec<Node>>)>,
    /// Changes outside the focused document also invalidate tabs/layout once.
    pub generation: u64,
    /// A project entered with no tab to show opens its README, else the
    /// first file at its root (`workbench.startupEditor: "readme"`). Native
    /// only, like the saved layout: fixtures open nothing by themselves.
    pub starting_file: bool,
    /// Optional override for live slot LRU cap (`WB-01`, defaults to `MAX_LIVE_SLOTS`).
    max_live_slots: Option<usize>,
    /// Optional override for background project `Host` cap (`WB-02`, defaults to `MAX_BACKGROUND_HOSTS`).
    max_background_hosts: Option<usize>,
    /// Most-recently-active workspace keys (`0` = most recent, `WB-02`).
    host_mru: Vec<String>,
    /// Slots currently in active IME composition reported by `EditorArea` (`WB-01`).
    composing_slots: std::collections::BTreeSet<SlotId>,
    /// Slots whose undo history lives only in their page, reported by `EditorArea` (`WB-01`).
    page_history_slots: std::collections::BTreeSet<SlotId>,
    /// Saved `SurfaceViewState`s queued to restore when `EditorArea` opens/rehydrates a slot (`WB-10`).
    pending_view_restores: BTreeMap<SlotId, super::view_state::SurfaceViewState>,
    /// Mapping of recently hibernated `SlotId -> (workspace_key, resource_key)` so `EditorArea::sync`
    /// can capture one final `SurfaceViewState` right before dropping `DocumentEditor` (`WB-01`, `WB-10`).
    evicted_slot_keys: BTreeMap<SlotId, (String, String)>,
    /// Multi-machine warm Cloud workspace index (`WorkspacePool`), symmetric with
    /// `MachinePool` so revisiting a Cloud Machine switches in 0ms without
    /// rerunning `opening::prepare`.
    cloud_pool: crate::documents::WorkspacePool,
    /// `(project_id, authority)` currently being prepared by `self.preparing`, if Cloud.
    preparing_cloud: Option<(String, crate::documents::AuthorityKey)>,
    /// Speculatively pre-warming Cloud workspaces (`project_id -> (authority, Documents)`)
    /// running on `IoLane::Observation` without disturbing the active workspace.
    prewarming: BTreeMap<String, (crate::documents::AuthorityKey, Documents)>,
    /// Newly pre-warmed Cloud workspaces ready for `Shell` to seed into
    /// `ExplorerSession::retained` and `MachinePool` silently.
    pub prewarmed: Vec<(std::sync::Arc<crate::workspace::Workspace>, Vec<Node>)>,
    pub failed_prewarms: Vec<FailedCloudOpen>,
}
impl Deref for Runtime {
    type Target = Documents;
    fn deref(&self) -> &Documents {
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get(id)) {
            if let Some(key) = host.state.layout.active_editor()
                && let Some(slot) = host.slots.values().find(|s| s.admitted && s.key == key)
            {
                return &slot.files;
            }
            return &host.empty;
        }
        &self.scratch
    }
}
impl DerefMut for Runtime {
    fn deref_mut(&mut self) -> &mut Documents {
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get_mut(id)) {
            if let Some(key) = host.state.layout.active_editor()
                && let Some(id) = host
                    .slots
                    .iter()
                    .find(|(_, s)| s.admitted && s.key == key)
                    .map(|(id, _)| *id)
            {
                return &mut host.slots.get_mut(&id).unwrap().files;
            }
            return &mut host.empty;
        }
        &mut self.scratch
    }
}
impl Runtime {
    pub fn workspace_key(&self) -> Option<&str> {
        self.active.as_deref()
    }
    pub fn cancel_resize(&mut self, workspace: &str, split: &str, ratio: f64) {
        if let Some(host) = self.hosts.get_mut(workspace) {
            host.state.layout.resize(split, ratio);
        }
    }
    pub fn state(&self) -> Option<&Workbench> {
        self.active
            .as_ref()
            .and_then(|id| self.hosts.get(id))
            .map(|h| &h.state)
    }
    pub fn state_mut(&mut self) -> Option<StateMut<'_>> {
        self.active
            .as_ref()
            .and_then(|id| self.hosts.get_mut(id))
            .map(|h| {
                h.sync_panes();
                StateMut(h)
            })
    }
    pub fn active_slot(&self) -> SlotId {
        self.state()
            .and_then(|s| s.layout.active_editor())
            .and_then(|key| self.slot_for_key(key))
            .unwrap_or(0)
    }
    pub fn slot_for_key(&self, key: &str) -> Option<SlotId> {
        self.active
            .as_ref()
            .and_then(|id| self.hosts.get(id))
            .and_then(|h| {
                h.slots
                    .iter()
                    .find(|(_, s)| s.admitted && s.key == key)
                    .map(|(id, _)| *id)
            })
    }
    pub fn visible_slots(&self) -> Vec<SlotId> {
        self.state()
            .map(|s| {
                s.layout
                    .root
                    .panes()
                    .into_iter()
                    .filter_map(|(_, key)| key.and_then(|k| self.slot_for_key(k)))
                    .collect()
            })
            .unwrap_or_else(|| vec![0])
    }
    /// The file currently being read into the active pane, and whether the
    /// workspace is remote (Cloud / other computer). Used to paint a centered
    /// loading animation immediately while switching Cloud files.
    pub fn loading_active_pane(&self) -> Option<(&std::path::Path, bool)> {
        let host = self.active.as_ref().and_then(|key| self.hosts.get(key))?;
        let remote = host
            .empty
            .workspace
            .as_ref()
            .is_some_and(|ws| ws.local_root().is_none());
        let active_key = host.state.layout.active_editor();
        host.slots
            .values()
            .find(|s| {
                s.files.busy()
                    && s.files.opened().is_none()
                    && s.drop_target.is_none()
                    && ((!s.admitted && s.opening == self.navigation)
                        || (s.admitted && active_key == Some(s.key.as_str()))
                        || (s.rehydrating.is_some() && active_key == Some(s.key.as_str())))
            })
            .map(|s| (s.path.as_path(), remote))
    }
    /// Whether the active pane is waiting on a remote (Cloud / device) file
    /// read, so native web content behind the loading overlay stays hidden.
    pub fn loading_remote_pane(&self) -> bool {
        self.loading_active_pane().is_some_and(|(_, remote)| remote)
    }
    pub fn slot(&self, id: SlotId) -> Option<&Documents> {
        if id == 0 {
            return Some(&self.scratch);
        }
        self.hosts
            .values()
            .find_map(|h| h.slots.get(&id).map(|s| &s.files))
    }
    /// Why the file of a workbench pane could not be read, while it shows
    /// that instead of a document: its path, the error and the file on this
    /// computer, if it is one.
    pub fn read_failure(&self, id: SlotId) -> Option<ReadFailure> {
        let slot = self.hosts.values().find_map(|h| h.slots.get(&id))?;
        if !slot.failed || slot.files.busy() {
            return None;
        }
        let ws = slot.files.workspace.as_ref();
        Some(ReadFailure {
            path: slot.path.clone(),
            error: slot.files.error.clone()?,
            local: ws
                .filter(|w| w.local_root().is_some())
                .and_then(|w| w.absolute(&slot.path).ok()),
        })
    }
    /// Read a failed pane's file again, in the same pane.
    pub fn retry_read(&mut self, id: SlotId, wake: &Wake) {
        let Some(slot) = self
            .hosts
            .values_mut()
            .find_map(|h| h.slots.get_mut(&id))
            .filter(|s| s.failed)
        else {
            return;
        };
        slot.failed = false;
        slot.reported_error = None;
        slot.files.copy.error = None;
        slot.files.begin(Intent::OpenFile(slot.path.clone()), wake);
        self.generation += 1;
        wake.notify();
    }
    /// The Save failed chip of one pane's document.
    pub fn retry_slot_save(&mut self, id: SlotId, wake: &Wake) {
        if let Some(files) = self.slot_mut(id) {
            files.retry_save(wake);
        }
    }
    pub fn set_draft_journal(
        &mut self,
        journal: Option<crate::platform::draft_journal::DraftJournal>,
    ) {
        self.draft_journal = journal.clone();
        self.scratch.set_draft_journal(journal.clone());
        for host in self.hosts.values_mut() {
            host.empty.set_draft_journal(journal.clone());
            for slot in host.slots.values_mut() {
                slot.files.set_draft_journal(journal.clone());
            }
        }
    }
    /// Current monotonic instant from this runtime's clock (`Instant::now()` by default).
    pub fn now(&self) -> std::time::Instant {
        self.clock
            .as_ref()
            .map_or_else(std::time::Instant::now, |clock| clock())
    }
    /// Injects a monotonic clock across the runtime and every retained document copy.
    pub fn set_clock(&mut self, clock: Option<crate::documents::MonotonicClock>) {
        self.clock = clock.clone();
        self.scratch.set_clock(clock.clone());
        if let Some(preparing) = &mut self.preparing {
            preparing.set_clock(clock.clone());
        }
        if let Some(recovering) = &mut self.recovering {
            recovering.set_clock(clock.clone());
        }
        for (_, docs) in self.prewarming.values_mut() {
            docs.set_clock(clock.clone());
        }
        for host in self.hosts.values_mut() {
            host.empty.set_clock(clock.clone());
            for slot in host.slots.values_mut() {
                slot.files.set_clock(clock.clone());
            }
        }
    }
    pub fn clear_hosted_drafts(&self) -> usize {
        self.scratch.clear_hosted_drafts()
    }
    pub fn take_conflict_copy_created(&mut self) -> Option<PathBuf> {
        self.conflict_copy_created
            .take()
            .or_else(|| self.scratch.conflict_copy_created.take())
    }
    pub(super) fn slot_mut(&mut self, id: SlotId) -> Option<&mut Documents> {
        if id == 0 {
            return Some(&mut self.scratch);
        }
        self.hosts
            .values_mut()
            .find_map(|h| h.slots.get_mut(&id).map(|s| &mut s.files))
    }
    pub fn retained_slots(&self) -> Vec<SlotId> {
        std::iter::once(0)
            .chain(self.hosts.values().flat_map(|h| h.slots.keys().copied()))
            .collect()
    }
    /// Whether the window is shutting down and must not start new mutations.
    pub fn is_quitting(&self) -> bool {
        self.quitting
    }
    /// Whether another workspace is currently being prepared to replace the active one.
    pub fn is_preparing(&self) -> bool {
        self.preparing.is_some()
    }
    pub fn busy(&self) -> bool {
        // A held resource barrier blocks its own paths and editor input, not
        // unrelated Explorer navigation or another retained project.
        let transitioning = |files: &Documents| files.busy() && !files.operation_ready();
        self.quitting
            || self.preparing.is_some()
            || transitioning(self.deref())
            || self
                .active
                .as_ref()
                .and_then(|key| self.hosts.get(key))
                .is_some_and(|host| host.slots.values().any(|s| transitioning(&s.files)))
    }
    pub fn file_window_open_failed(&self) -> bool {
        self.bound_file.is_some() && !self.busy() && self.opened().is_none()
    }
    /// Busy with something a new project choice must wait for: quitting,
    /// or a document in a transition. A project still being prepared is
    /// not one; the new choice replaces it.
    pub fn navigation_blocked(&self) -> bool {
        let transitioning = |files: &Documents| files.busy() && !files.operation_ready();
        self.quitting
            || transitioning(self.deref())
            || self
                .active
                .as_ref()
                .and_then(|key| self.hosts.get(key))
                .is_some_and(|host| host.slots.values().any(|s| transitioning(&s.files)))
    }
    pub fn open_paths(&self) -> Vec<PathBuf> {
        match self.active.as_ref().and_then(|key| self.hosts.get(key)) {
            Some(host) => host
                .slots
                .values()
                .filter_map(|s| s.files.opened().map(|(_, p)| p.to_owned()))
                .chain(host.hibernated.values().map(|h| h.path.clone()))
                .collect(),
            None => self
                .scratch
                .opened()
                .map(|(_, p)| vec![p.to_owned()])
                .unwrap_or_default(),
        }
    }
}
