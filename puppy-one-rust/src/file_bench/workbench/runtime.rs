//! Retained workspace/document runtimes. Reuses Documents' save coordinator for
//! every Working Copy; focus/layout operations never run its read/save barriers.
//! A document host is retained until an explicit, successfully drained close.
use super::catalog::{Input, Workbench, resource_key};
use crate::{
    documents::{ClientMessage, Documents, HostMessage, Intent},
    model::Node,
    wake::Wake,
    workspace,
};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    path::PathBuf,
};

mod drops;
mod operations;
mod persistence;
pub use drops::StateMut;
#[cfg(test)]
mod tests;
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
    last_cloud_failure: Option<crate::workspace::cloud::opening::Failure>,
    /// A quiet reopen of the hosted Project shown, whose lease the service
    /// ended ([`Runtime::recover_cloud`]): prepared out of sight.
    recovering: Option<Documents>,
    /// How the last quiet reopen ended (`Err` says why), taken once.
    recovery: Option<Result<(), String>>,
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
    pub fn clear_hosted_drafts(&self) -> usize {
        self.scratch.clear_hosted_drafts()
    }
    pub fn take_conflict_copy_created(&mut self) -> Option<PathBuf> {
        self.conflict_copy_created
            .take()
            .or_else(|| self.scratch.conflict_copy_created.take())
    }
    fn slot_mut(&mut self, id: SlotId) -> Option<&mut Documents> {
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
    /// Explicit Cloud opening in this window (`useCloudWorkspaceSwitch`):
    /// - Warm `WorkspacePool` hit (`0ms`): reuses the already-authorized live
    ///   `Host` in `self.hosts` without rerunning `opening::prepare`.
    /// - In-flight pre-warm hit: promotes the running background preparation so
    ///   no network work is duplicated.
    /// - Cold miss: prepares beside the visible host, which stays retained and
    ///   keeps its drafts; only a read root replaces what the window shows.
    pub fn open_cloud(
        &mut self,
        broker: std::sync::Arc<crate::cloud::auth::Broker>,
        binding: crate::cloud::auth::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        if self.quitting {
            return;
        }
        let authority = crate::documents::AuthorityKey::from_binding(&binding);
        // 1. Warm WorkspacePool hit: 0ms switch when host is live and healthy.
        if let Some(host_key) = self.cloud_pool.lookup(&authority, &project) {
            let healthy = self
                .hosts
                .get(&host_key)
                .and_then(|h| h.empty.workspace.as_deref())
                .is_some_and(|ws| !ws.lost());
            if healthy {
                self.navigation += 1;
                self.revoke_preparing();
                self.activate_workspace(host_key);
                wake.notify();
                return;
            }
            self.cloud_pool.evict_project(&project);
        }
        self.navigation += 1;
        self.revoke_preparing();
        // 2. Promote an already-running speculative pre-warm if matching authority.
        if let Some((pre_auth, pre_docs)) = self.prewarming.remove(&project) {
            if pre_auth == authority {
                self.preparing = Some(pre_docs);
                self.preparing_cloud = Some((project, authority));
                self.generation += 1;
                wake.notify();
                return;
            }
            let mut stale = pre_docs;
            stale.cancel_cloud();
        }
        // 3. Cold Cloud preparation.
        let mut preparing = Documents::default();
        preparing.open_cloud(broker, binding, project.clone(), wake);
        self.preparing = Some(preparing);
        self.preparing_cloud = Some((project, authority));
        self.generation += 1;
        wake.notify();
    }

    /// Whether `project` already has a live, authorized `Arc<Workspace>` in
    /// the warm `WorkspacePool` (zero-latency hit without waking compute).
    pub fn has_warm_cloud(
        &self,
        binding: &crate::cloud::auth::model::Binding,
        project: &str,
    ) -> bool {
        let authority = crate::documents::AuthorityKey::from_binding(binding);
        self.cloud_pool
            .peek(&authority, project)
            .and_then(|host_key| self.hosts.get(host_key))
            .and_then(|h| h.empty.workspace.as_deref())
            .is_some_and(|ws| !ws.lost())
    }

    /// Speculatively warms a Cloud Machine workspace on the low-priority
    /// background lane without disturbing the active workspace or `preparing`.
    pub fn prewarm_cloud(
        &mut self,
        broker: std::sync::Arc<crate::cloud::auth::Broker>,
        binding: crate::cloud::auth::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        const MAX_CONCURRENT_PREWARMS: usize = 2;
        if self.quitting || self.file_window {
            return;
        }
        let authority = crate::documents::AuthorityKey::from_binding(&binding);
        if let Some(host_key) = self.cloud_pool.lookup(&authority, &project)
            && self
                .hosts
                .get(&host_key)
                .and_then(|h| h.empty.workspace.as_deref())
                .is_some_and(|ws| !ws.lost())
        {
            return;
        }
        if self
            .preparing_cloud
            .as_ref()
            .is_some_and(|(p, a)| *p == project && *a == authority)
        {
            return;
        }
        if self
            .prewarming
            .get(&project)
            .is_some_and(|(a, _)| *a == authority)
        {
            return;
        }
        if self.prewarming.len() >= MAX_CONCURRENT_PREWARMS
            && let Some(oldest_key) = self.prewarming.keys().next().cloned()
            && let Some((_, mut oldest)) = self.prewarming.remove(&oldest_key)
        {
            oldest.cancel_cloud();
        }
        let mut docs = Documents::default();
        docs.prewarm_cloud(broker, binding, project.clone(), wake);
        self.prewarming.insert(project, (authority, docs));
    }

    /// Clears every pooled Cloud workspace and cancels in-flight speculative
    /// pre-warms (called when Cloud authority changes or is revoked).
    pub fn clear_cloud_pool(&mut self) {
        self.cloud_pool.clear();
        self.preparing_cloud = None;
        for (_, (_, mut docs)) in std::mem::take(&mut self.prewarming) {
            docs.cancel_cloud();
        }
        self.prewarmed.clear();
    }
    /// Another computer's folder opens here; what shows stays until it is in.
    pub fn open_device(
        &mut self,
        hosts: std::sync::Arc<crate::workspace::hosts::remote::Hosts>,
        opened: crate::workspace::hosts::device::Opened,
        wake: &Wake,
    ) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        self.revoke_preparing();
        self.preparing_device = Some(opened.folder.clone());
        let mut preparing = Documents::default();
        preparing.open_device(hosts, opened, wake);
        self.preparing = Some(preparing);
        self.generation += 1;
        wake.notify();
    }
    /// The other computer's folder being opened.
    pub fn preparing_device(&self) -> Option<&str> {
        self.preparing_device.as_deref()
    }
    /// A newer selection replaces the one being prepared: a Cloud opening in
    /// flight is cancelled, never left to finish unobserved.
    /// A local folder is being opened.
    pub fn opening_root(&self) -> bool {
        self.preparing_root.is_some()
    }
    /// The local folder being opened.
    pub fn preparing_root(&self) -> Option<&std::path::Path> {
        self.preparing_root.as_deref()
    }
    fn revoke_preparing(&mut self) {
        self.preparing_root = None;
        self.preparing_device = None;
        self.preparing_cloud = None;
        if let Some(mut previous) = self.preparing.take() {
            previous.cancel_cloud();
        }
        if let Some(mut recovering) = self.recovering.take() {
            recovering.cancel_cloud();
        }
    }
    /// The service ended the lease of the hosted Project shown (it was
    /// replaced or retired while open): nothing it holds reads or saves
    /// until it is reopened.
    pub fn lease_lost(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.hosts.get(key))
            .and_then(|host| host.empty.workspace.as_deref())
            .is_some_and(|ws| in_cloud(ws) && ws.lost())
    }
    /// A quiet reopen is on its way.
    pub fn recovering(&self) -> bool {
        self.recovering.is_some()
    }
    /// How the last quiet reopen ended, once.
    pub fn take_recovery(&mut self) -> Option<Result<(), String>> {
        self.recovery.take()
    }
    /// Reopens the hosted Project shown under a new lease without an opening
    /// on screen: its retained documents are rebound and keep their drafts
    /// (`DP-01`). An opening the person started is never replaced; one they
    /// start replaces this.
    pub fn recover_cloud(
        &mut self,
        broker: std::sync::Arc<crate::cloud::auth::Broker>,
        binding: crate::cloud::auth::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        if self.quitting || self.preparing.is_some() || self.recovering.is_some() {
            return;
        }
        let mut recovering = Documents::default();
        recovering.open_cloud(broker, binding, project, wake);
        self.recovering = Some(recovering);
    }
    /// The same storage opened again under a new lease (the same account's
    /// Project root): its retained Working Copies are rebound, never
    /// replaced, and keep their drafts. `false` when no host retains it.
    fn rebind_host(
        &mut self,
        key: &str,
        ws: &std::sync::Arc<crate::workspace::Workspace>,
        rows: &[Node],
        wake: &Wake,
    ) -> bool {
        let Some(host) = self.hosts.get_mut(key) else {
            return false;
        };
        if host
            .empty
            .workspace
            .as_ref()
            .is_none_or(|current| !std::sync::Arc::ptr_eq(current, ws))
        {
            if let Some(previous) = host.empty.workspace.take() {
                previous.revoke();
            }
            let mut empty =
                Documents::in_workspace_with_journal(ws.clone(), self.draft_journal.clone());
            empty.task_scope = self.scratch.task_scope.clone();
            host.empty = empty;
            host.rows = rows.to_vec();
            for slot in host.slots.values_mut() {
                slot.files.rebind_workspace(ws.clone(), wake);
            }
        }
        true
    }
    /// The visible phase of a Cloud opening in progress.
    pub fn cloud_opening(&self) -> Option<crate::workspace::cloud::opening::Phase> {
        self.preparing
            .as_ref()
            .and_then(|p| *p.cloud_phase.lock().unwrap())
            .or(*self.scratch.cloud_phase.lock().unwrap())
    }
    /// Why the last Cloud opening failed, taken once.
    pub fn take_cloud_failure(&mut self) -> Option<crate::workspace::cloud::opening::Failure> {
        self.last_cloud_failure.take()
    }
    /// Cancel a Cloud opening: the current host stays as it was.
    pub fn cancel_cloud(&mut self) {
        if let Some(preparing) = &mut self.preparing
            && preparing.cloud_phase.lock().unwrap().is_some()
        {
            preparing.cancel_cloud();
            self.preparing = None;
            self.preparing_cloud = None;
        }
        self.scratch.cancel_cloud();
        self.generation += 1;
    }
    /// Show no host (the Homepage covers the workspace chrome): a revoked
    /// Cloud selection. Retained hosts keep their drafts; nothing is closed
    /// or saved here.
    pub fn deactivate(&mut self) {
        self.navigation += 1;
        self.revoke_preparing();
        self.pause_hidden_cloud();
        self.active = None;
        self.generation += 1;
    }
    pub fn begin(&mut self, mut intent: Intent, wake: &Wake) {
        if self.quitting {
            return;
        }
        if let Some(bound) = &self.bound_file {
            let allowed = match &intent {
                Intent::OpenFolder(root) => bound.parent() == Some(root.as_path()),
                Intent::OpenSingleFile(path) => path == bound,
                _ => true,
            };
            if !allowed {
                self.error = Some("This window is bound to a single file".into());
                wake.notify();
                return;
            }
            if matches!(intent, Intent::OpenFolder(_)) {
                intent = Intent::OpenSingleFile(bound.clone());
            }
        }
        if let Intent::OpenSingleFile(path) = &intent {
            self.bound_file = Some(path.clone());
            self.file_window = true;
        }
        match intent {
            Intent::OpenFolder(_) | Intent::OpenSingleFile(_) => {
                let path = match &intent {
                    Intent::OpenFolder(path) => path.clone(),
                    Intent::OpenSingleFile(path) => match path.parent() {
                        Some(root) => root.to_path_buf(),
                        None => return,
                    },
                    _ => unreachable!(),
                };
                self.navigation += 1;
                // Reuse only an already-admitted local root. No I/O on a hit.
                if matches!(intent, Intent::OpenFolder(_))
                    && let Some(key) = self
                        .hosts
                        .iter()
                        .find(|(_, h)| {
                            h.empty
                                .workspace
                                .as_ref()
                                .is_some_and(|ws| ws.local_root() == Some(path.as_path()))
                        })
                        .map(|(key, _)| key.clone())
                {
                    self.revoke_preparing();
                    self.activate_workspace(key);
                    wake.notify();
                    return;
                }
                self.revoke_preparing();
                let mut preparing = Documents::default();
                preparing.file_window = self.file_window;
                self.preparing_root = Some(path.clone());
                preparing.begin(intent, wake);
                self.preparing = Some(preparing);
            }
            Intent::OpenFile(path) => {
                if self.mutation_blocks(&path) {
                    self.error = Some("This resource has a pending file operation".into());
                    return;
                }
                let Some(ws) = self.workspace.clone() else {
                    self.scratch.begin(Intent::OpenFile(path), wake);
                    return;
                };
                if self.active.is_none() {
                    self.scratch.begin(Intent::OpenFile(path), wake);
                    return;
                }
                if self.lease_lost() || self.recovering.is_some() {
                    self.reopen_file = Some(path);
                    wake.notify();
                    return;
                }
                let key = match ws.resource_id(&path) {
                    Ok(id) if !id.path.is_root() => resource_key(&id),
                    _ => return,
                };
                self.navigation += 1;
                if let Some(id) = self.slot_for_key(&key) {
                    self.activate(&key);
                    // Opening a file whose read failed reads it again.
                    self.retry_read(id, wake);
                    wake.notify();
                    return;
                }
                let host = self.hosts.get_mut(self.active.as_ref().unwrap()).unwrap();
                let hibernated = host.hibernated.remove(&key);
                // A file still loading (a restored tab, a drop) is the one
                // asked for: it opens here, and its failure says why.
                if let Some(slot) = host.slots.values_mut().find(|s| s.key == key) {
                    slot.opening = self.navigation;
                    slot.restored = false;
                    slot.rehydrating = None;
                    slot.drop_target = None;
                    return;
                }
                self.serial += 1;
                let mut files =
                    Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
                files.task_scope = self.scratch.task_scope.clone();
                files.file_window = self.file_window;
                if let Some(hibernated) = hibernated {
                    files.inherit_document_models(hibernated.models);
                }
                files.begin(Intent::OpenFile(path.clone()), wake);
                host.slots.insert(
                    self.serial,
                    Slot {
                        key,
                        path,
                        files,
                        admitted: false,
                        failed: false,
                        opening: self.navigation,
                        closing: false,
                        reported_error: None,
                        restored: false,
                        rehydrating: None,
                        drop_target: None,
                    },
                );
                self.generation += 1;
            }
            Intent::CloseFile => {
                let id = self.active_slot();
                if id == 0
                    && let Some(key) = self
                        .state()
                        .and_then(|s| s.layout.active_editor())
                        .map(str::to_owned)
                    && self.is_hibernated_or_loading(&key)
                {
                    self.close_editor_key(&key, wake);
                    return;
                }
                self.close_slot(id, wake);
            }
            Intent::Quit => {
                if !self.operations_idle() {
                    self.error = Some(
                        "Finish or reconcile the pending file operation before closing".into(),
                    );
                    return;
                }
                self.revoke_preparing();
                self.quitting = true;
                self.allow_quit = false;
                for id in self.retained_slots() {
                    if let Some(files) = self.slot_mut(id) {
                        files.begin(Intent::Quit, wake);
                    }
                }
            }
            other => self.deref_mut().begin(other, wake),
        }
        self.generation += 1;
        wake.notify();
    }
    pub fn activate(&mut self, key: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.activate(key);
        }
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get_mut(id)) {
            let path = host
                .slots
                .values()
                .find(|s| s.key == key)
                .map(|s| s.path.clone())
                .or_else(|| host.hibernated.get(key).map(|h| h.path.clone()));
            if let Some(path) = path {
                host.record_recent(path);
            }
        }
        self.generation += 1;
    }
    pub fn activate_with_wake(&mut self, key: &str, wake: &Wake) {
        self.activate(key);
        self.rehydrate_visible_hibernated(wake);
        wake.notify();
    }
    pub fn focus(&mut self, pane: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.focus(pane);
        }
        self.generation += 1;
    }
    /// Closing a pane is a navigation: a document still loading into it
    /// stays open as a tab but no longer takes a pane when its read lands.
    pub fn close_pane(&mut self, pane: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.close_pane(pane);
        }
        self.generation += 1;
    }
    pub fn close_editor_key(&mut self, key: &str, wake: &Wake) {
        if self.quitting {
            return;
        }
        if let Some(id) = self.slot_for_key(key) {
            self.close_slot(id, wake);
            return;
        }
        if let Some(active_ws) = self.active.clone()
            && let Some(host) = self.hosts.get_mut(&active_ws)
        {
            if let Some((_, slot)) = host.slots.iter().find(|(_, s)| s.key == key)
                && slot.files.busy()
            {
                return;
            }
            host.slots.retain(|_, s| s.key != key);
            host.hibernated.remove(key);
            host.state.close(key);
            host.sync_panes();
            self.generation += 1;
        }
        self.rehydrate_visible_hibernated(wake);
        wake.notify();
    }
    pub fn close_slot(&mut self, id: SlotId, wake: &Wake) {
        if self.quitting {
            return;
        }
        if self.mutation_owns_slot(id) {
            self.error = Some(
                "Finish or reconcile the pending file operation before closing this document"
                    .into(),
            );
            return;
        }
        if id == 0 {
            self.scratch.begin(Intent::CloseFile, wake);
            return;
        }
        for host in self.hosts.values_mut() {
            if let Some(slot) = host.slots.get_mut(&id)
                && !slot.closing
                && !slot.files.busy()
            {
                slot.closing = true;
                slot.files.begin(Intent::CloseFile, wake);
            }
        }
        self.generation += 1;
    }
    fn activate_workspace(&mut self, key: String) {
        self.pause_hidden_cloud();
        self.host_mru.retain(|k| k != &key);
        self.host_mru.insert(0, key.clone());
        let host = &self.hosts[&key];
        self.tree_update = Some(host.rows.clone());
        self.active = Some(key);
        self.resume_cloud = true;
        self.generation += 1;
    }
    /// The visible host leaves the screen: a hosted one releases its
    /// document subscriptions (Agent runs are not this host's to stop).
    fn pause_hidden_cloud(&mut self) {
        if let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key))
            && host
                .empty
                .workspace
                .as_ref()
                .is_some_and(|ws| ws.local_root().is_none())
        {
            for slot in host.slots.values_mut() {
                slot.files.pause_watch();
            }
        }
    }
    /// A hosted host shows again: subscribe and revalidate its documents.
    fn resume_visible_cloud(&mut self, wake: &Wake) {
        if let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key))
            && host
                .empty
                .workspace
                .as_ref()
                .is_some_and(|ws| ws.local_root().is_none())
        {
            for slot in host.slots.values_mut() {
                slot.files.resume_watch(wake);
            }
        }
    }
    pub fn client_for(&mut self, slot: SlotId, message: ClientMessage, wake: &Wake) {
        if let ClientMessage::RetryRead = message {
            return self.retry_read(slot, wake);
        }
        // Hidden slots may acknowledge snapshots and save, but cannot navigate;
        // a file window's lone file has no neighbours to open.
        if let ClientMessage::OpenPaths { paths } = message {
            if slot == self.active_slot()
                && !self.file_window
                && let Some(path) = paths.first()
            {
                self.begin(
                    Intent::OpenFile(PathBuf::from(path.trim_start_matches('/'))),
                    wake,
                );
            }
            return;
        }
        if let Some(files) = self.slot_mut(slot) {
            files.client(message, wake);
        }
    }
    pub fn take_outgoing(&mut self) -> Vec<(SlotId, HostMessage)> {
        let mut messages: Vec<_> = std::mem::take(&mut self.scratch.outgoing)
            .into_iter()
            .map(|m| (0, m))
            .collect();
        for host in self.hosts.values_mut() {
            for (id, slot) in &mut host.slots {
                messages.extend(
                    std::mem::take(&mut slot.files.outgoing)
                        .into_iter()
                        .map(|m| (*id, m)),
                );
            }
        }
        messages
    }
    pub fn load_children(&mut self, path: PathBuf, wake: &Wake) {
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get_mut(id)) {
            host.empty.load_children(path, wake);
        } else {
            self.scratch.load_children(path, wake);
        }
    }
    /// "Close Anyway" after a refused close: the window may close with the
    /// changes that could not be saved left unsaved (after persisting any
    /// unflushable drafts to the local recovery journal, `DP-10`).
    pub fn abandon_unsaved(&mut self) {
        self.scratch.abandon_unsaved();
        for host in self.hosts.values_mut() {
            host.empty.abandon_unsaved();
            for slot in host.slots.values_mut() {
                slot.files.abandon_unsaved();
            }
        }
        self.close_refused = false;
        self.abandoned = true;
        self.quitting = true;
        self.allow_quit = true;
    }
    pub fn cancel_quit(&mut self, wake: &Wake) {
        if self.abandoned {
            return;
        }
        self.quitting = false;
        self.allow_quit = false;
        for id in self.retained_slots() {
            if let Some(files) = self.slot_mut(id) {
                files.cancel_quit(wake);
            }
        }
    }
    pub fn poll(&mut self, wake: &Wake) {
        if self.abandoned {
            self.poll_metadata();
            self.persist_metadata(wake, true);
            return;
        }
        if std::mem::take(&mut self.resume_cloud) {
            self.resume_visible_cloud(wake);
        }
        self.poll_metadata();
        self.open_starting_file(wake);
        self.rehydrate_visible_hibernated(wake);
        let scratch_notices = self.scratch.notice_state_key();
        self.scratch.poll(wake);
        if self.scratch.notice_state_key() != scratch_notices {
            self.generation += 1;
        }
        if self.active.is_none() {
            self.tree_update = self.scratch.tree_update.take().or(self.tree_update.take());
            self.children_update = self.scratch.children_update.take();
        }
        if let Some(preparing) = &mut self.preparing {
            preparing.poll(wake);
            if let Some(error) = preparing.error.take() {
                let failure = preparing.cloud_failure.lock().unwrap().take();
                // A Header switch shows its own recovery; other openings
                // report through the error dialog.
                match (failure, self.preparing_root.take()) {
                    (Some(failure), _) => self.last_cloud_failure = Some(failure),
                    (None, Some(root)) => self.root_failure = Some((root, error)),
                    (None, None) => self.error = Some(error),
                }
                self.preparing = None;
                self.preparing_device = None;
                self.preparing_cloud = None;
            } else if let Some(rows) = preparing.tree_update.take() {
                let ws = preparing.workspace.clone().unwrap();
                let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                if !self.rebind_host(&key, &ws, &rows, wake) {
                    let mut empty =
                        Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
                    empty.task_scope = self.scratch.task_scope.clone();
                    self.hosts.insert(
                        key.clone(),
                        Host {
                            empty,
                            state: Workbench::default(),
                            slots: BTreeMap::new(),
                            hibernated: BTreeMap::new(),
                            view_states: super::view_state::ViewStateStore::new(),
                            recent_files: Vec::new(),
                            rows,
                            starting: !self.file_window,
                            metadata_loaded: self.file_window
                                || self
                                    .storage
                                    .as_ref()
                                    .is_none_or(|store| !store.load(key.clone(), wake)),
                            metadata_value: None,
                            metadata_due: None,
                            pane_lifetimes: BTreeMap::new(),
                            pane_serial: 0,
                        },
                    );
                }
                if let Some((project, authority)) = self.preparing_cloud.take() {
                    self.cloud_pool.record(authority, project, key.clone());
                }
                self.preparing = None;
                self.preparing_root = None;
                self.preparing_device = None;
                self.activate_workspace(key);
            }
        }
        if !self.prewarming.is_empty() {
            let projects: Vec<String> = self.prewarming.keys().cloned().collect();
            for project in projects {
                let mut finished: Option<
                    Option<(
                        crate::documents::AuthorityKey,
                        std::sync::Arc<crate::workspace::Workspace>,
                        Vec<Node>,
                    )>,
                > = None;
                if let Some((authority, docs)) = self.prewarming.get_mut(&project) {
                    docs.poll(wake);
                    if docs.error.take().is_some() {
                        finished = Some(None);
                    } else if let Some(rows) = docs.tree_update.take()
                        && let Some(ws) = docs.workspace.clone()
                    {
                        finished = Some(Some((authority.clone(), ws, rows)));
                    }
                }
                if let Some(outcome) = finished {
                    self.prewarming.remove(&project);
                    if let Some((authority, ws, rows)) = outcome {
                        let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                        if !self.rebind_host(&key, &ws, &rows, wake) {
                            let mut empty = Documents::in_workspace_with_journal(
                                ws.clone(),
                                self.draft_journal.clone(),
                            );
                            empty.task_scope = self.scratch.task_scope.clone();
                            self.hosts.insert(
                                key.clone(),
                                Host {
                                    empty,
                                    state: Workbench::default(),
                                    slots: BTreeMap::new(),
                                    hibernated: BTreeMap::new(),
                                    view_states: super::view_state::ViewStateStore::new(),
                                    recent_files: Vec::new(),
                                    rows: rows.clone(),
                                    starting: false,
                                    metadata_loaded: true,
                                    metadata_value: None,
                                    metadata_due: None,
                                    pane_lifetimes: BTreeMap::new(),
                                    pane_serial: 0,
                                },
                            );
                        }
                        self.cloud_pool.record(authority, project, key);
                        self.prewarmed.push((ws, rows));
                    }
                }
            }
        }
        if let Some(recovering) = &mut self.recovering {
            recovering.poll(wake);
            if let Some(error) = recovering.error.take() {
                self.recovering = None;
                self.reopen_file = None;
                self.recovery = Some(Err(error));
            } else if let Some(rows) = recovering.tree_update.take() {
                let ws = recovering.workspace.clone().unwrap();
                self.recovering = None;
                let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                let file = self.reopen_file.take();
                if !self.rebind_host(&key, &ws, &rows, wake) {
                    // Nothing retains it any more: nothing to rebind.
                    ws.revoke();
                } else if self.active.as_deref() == Some(key.as_str()) {
                    self.activate_workspace(key);
                    if let Some(path) = file {
                        self.begin(Intent::OpenFile(path), wake);
                    }
                }
                self.recovery = Some(Ok(()));
            }
        }
        let mut quit_failed = false;
        for (key, host) in &mut self.hosts {
            host.empty.poll(wake);
            if self.active.as_ref() == Some(key) {
                self.children_update = host
                    .empty
                    .children_update
                    .take()
                    .or(self.children_update.take());
            }
            let mut remove = Vec::new();
            let mut admitted_recent = Vec::new();
            for (id, slot) in &mut host.slots {
                let before = (slot.files.status_key(), slot.files.notice_state_key());
                slot.files.poll(wake);
                if before != (slot.files.status_key(), slot.files.notice_state_key()) {
                    self.generation += 1;
                }
                if let Some(created) = slot.files.conflict_copy_created.take() {
                    self.conflict_copy_created = Some(created);
                    self.generation += 1;
                }
                // A file refused because the Project's lease ended opens
                // again once it is back, without a dialog.
                if let Some(path) = slot.files.lease_refused.take()
                    && slot.files.workspace.as_deref().is_some_and(in_cloud)
                {
                    slot.reported_error = slot.files.error.clone();
                    self.reopen_file.get_or_insert(path);
                }
                // A restored tab whose file is gone, or is not a file, was
                // the saved layout's word, not a request: it closes quietly
                // (`retainResolvedDocuments`).
                let gone = slot.restored
                    && !slot.admitted
                    && slot.files.error.is_some()
                    && slot.files.opened().is_none()
                    && !slot.files.busy()
                    && slot.files.read_error.is_some_and(|kind| {
                        matches!(
                            kind,
                            crate::workspace::ErrorKind::NotFound
                                | crate::workspace::ErrorKind::InvalidInput
                        )
                    });
                if gone {
                    host.state.close(&slot.key);
                    remove.push(*id);
                    self.generation += 1;
                    continue;
                }
                // A file a workbench pane could not read: the pane says
                // why, instead of a window dialog (`FilePreview` error).
                // Not a regular file (a folder, a link) never becomes a pane,
                // and a Cloud read refused by an ended lease opens again.
                let read_failed = slot.files.error.is_some()
                    && slot.files.read_error.is_some_and(|kind| {
                        !matches!(
                            kind,
                            crate::workspace::ErrorKind::InvalidInput
                                | crate::workspace::ErrorKind::StaleLease
                        )
                    })
                    && slot.files.opened().is_none()
                    && !slot.files.busy()
                    && !self.file_window
                    && slot.drop_target.is_none()
                    && (!slot.admitted || slot.failed);
                if read_failed {
                    if !slot.admitted {
                        // A hibernated or restored tab is in place already.
                        slot.restored = false;
                        if slot.rehydrating.take().is_none() {
                            let input = Input {
                                id: slot.key.clone(),
                                label: slot
                                    .path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            };
                            if slot.opening == self.navigation && self.active.as_ref() == Some(key)
                            {
                                host.state.open(input);
                            } else if !host.state.catalog.editors.iter().any(|e| e.id == input.id) {
                                host.state.catalog.editors.push(input);
                            }
                        }
                        slot.admitted = true;
                    }
                    if !slot.failed {
                        slot.failed = true;
                        self.generation += 1;
                    }
                    slot.reported_error = slot.files.error.clone();
                } else if let Some(error) = &slot.files.error {
                    if !slot.restored && slot.reported_error.as_ref() != Some(error) {
                        self.error = Some(error.clone());
                        slot.reported_error = Some(error.clone());
                    }
                    if !slot.admitted {
                        if let Some(path) = slot.rehydrating.take() {
                            host.hibernated.insert(
                                slot.key.clone(),
                                super::retention::HibernatedSlot {
                                    path,
                                    failed_at_navigation: Some(self.navigation),
                                    models: slot.files.take_document_models(),
                                    restored: slot.restored,
                                },
                            );
                        }
                        remove.push(*id);
                    }
                    if !slot.files.busy() && slot.files.opened().is_some() {
                        slot.closing = false;
                        quit_failed |= self.quitting;
                    }
                }
                if !slot.admitted
                    && let Some((_, path)) = slot.files.opened()
                {
                    let input = Input {
                        id: slot.key.clone(),
                        label: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    };
                    if let Some(target) = slot.drop_target.take() {
                        if host.pane_lifetimes.get(&target.pane) == Some(&target.lifetime) {
                            host.state.open_at_edge(
                                input,
                                &target.pane,
                                target.direction,
                                target.placement,
                            );
                        } else {
                            remove.push(*id);
                        }
                    } else if slot.rehydrating.take().is_some() {
                        if let Some(existing) = host
                            .state
                            .catalog
                            .editors
                            .iter_mut()
                            .find(|e| e.id == input.id)
                        {
                            *existing = input;
                        } else {
                            host.state.open(input);
                        }
                        host.view_states.touch(&slot.key);
                    } else if slot.opening == self.navigation && self.active.as_ref() == Some(key) {
                        host.state.open(input);
                    } else if let Some(existing) = host
                        .state
                        .catalog
                        .editors
                        .iter_mut()
                        .find(|e| e.id == input.id)
                    {
                        *existing = input;
                    } else {
                        host.state.catalog.editors.push(input);
                    }
                    slot.admitted = true;
                    slot.restored = false;
                    let admitted_path = slot.path.clone();
                    if let Some(vs) = host.view_states.get(&slot.key).cloned() {
                        self.pending_view_restores.insert(*id, vs);
                    }
                    self.generation += 1;
                    // Record after the slot borrow ends.
                    admitted_recent.push(admitted_path);
                }
                if slot.closing && !slot.files.busy() && slot.files.opened().is_none() {
                    host.state.close(&slot.key);
                    remove.push(*id);
                    self.generation += 1;
                }
                if self.quitting
                    && !slot.files.allow_quit
                    && !slot.files.busy()
                    && slot.files.error.is_none()
                {
                    slot.files.begin(Intent::Quit, wake);
                }
            }
            for id in remove {
                host.slots.remove(&id);
            }
            for path in admitted_recent {
                host.record_recent(path);
            }
            host.sync_panes();
        }
        if let Some(error) = self.scratch.error.take() {
            self.error = Some(error);
            quit_failed |= self.quitting;
        }
        if quit_failed {
            self.cancel_quit(wake);
            self.close_refused = true;
        }
        self.poll_mutations(wake);
        self.poll_metadata();
        if !self.quitting {
            self.enforce_slot_retention();
            self.rehydrate_visible_hibernated(wake);
            self.enforce_background_host_limit(wake);
        }
        self.persist_metadata(wake, self.quitting);
        if self.quitting {
            self.allow_quit = self.metadata_inflight == 0
                && self.hosts.values().all(|h| h.metadata_due.is_none())
                && self
                    .retained_slots()
                    .into_iter()
                    .all(|id| self.slot(id).is_some_and(|f| f.allow_quit));
        }
    }

    /// `activeDocumentSessions`: flush every retained Working Copy, including
    /// background projects, exactly once when its window loses focus.
    pub fn flush_pending_auto_save(&mut self, wake: &Wake) {
        self.scratch.flush_pending_auto_save(wake);
        for host in self.hosts.values_mut() {
            for slot in host.slots.values_mut() {
                slot.files.flush_pending_auto_save(wake);
            }
        }
    }

    /// Configures the per-workspace live slot LRU cap (`WB-01`, `WB-30`).
    pub fn set_max_live_slots(&mut self, max_live_slots: usize) {
        self.max_live_slots = Some(max_live_slots.max(1));
    }

    pub fn effective_max_live_slots(&self) -> usize {
        self.max_live_slots
            .unwrap_or(super::retention::MAX_LIVE_SLOTS)
            .max(1)
    }

    /// Configures the per-window background project `Host` cap (`WB-02`).
    pub fn set_max_background_hosts(&mut self, max_background_hosts: usize) {
        self.max_background_hosts = Some(max_background_hosts);
    }

    pub fn effective_max_background_hosts(&self) -> usize {
        self.max_background_hosts
            .unwrap_or(super::retention::MAX_BACKGROUND_HOSTS)
    }

    /// Marks whether `slot` currently has active IME composition (`WB-01`).
    pub fn set_slot_composing(&mut self, slot: SlotId, composing: bool) {
        if composing {
            self.composing_slots.insert(slot);
        } else {
            self.composing_slots.remove(&slot);
        }
    }

    /// Marks whether `slot`'s undo history lives only in its page (`WB-01`).
    pub fn set_slot_page_history(&mut self, slot: SlotId, held: bool) {
        if held {
            self.page_history_slots.insert(slot);
        } else {
            self.page_history_slots.remove(&slot);
        }
    }

    /// Records `state` into the owning workspace's bounded `ViewStateStore` (`WB-10`).
    pub fn record_view_state(&mut self, slot: SlotId, state: super::view_state::SurfaceViewState) {
        if slot == 0 {
            return;
        }
        for host in self.hosts.values_mut() {
            if let Some(s) = host.slots.get(&slot) {
                host.view_states.insert(s.key.clone(), state);
                return;
            }
        }
        if let Some((ws_key, res_key)) = self.evicted_slot_keys.remove(&slot)
            && let Some(host) = self.hosts.get_mut(&ws_key)
        {
            host.view_states.insert(res_key, state);
        }
    }

    /// Records `state` directly by `resource_key` for the active workspace (`WB-10`).
    pub fn record_view_state_for_key(
        &mut self,
        resource_key: &str,
        state: super::view_state::SurfaceViewState,
    ) {
        if let Some(active_ws) = self.active.clone()
            && let Some(host) = self.hosts.get_mut(&active_ws)
        {
            host.view_states.insert(resource_key.to_owned(), state);
        }
    }

    /// Reads the stored `SurfaceViewState` for `resource_key` in the active workspace (`WB-10`).
    pub fn view_state_for_key(
        &self,
        resource_key: &str,
    ) -> Option<super::view_state::SurfaceViewState> {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .and_then(|h| h.view_states.get(resource_key).cloned())
    }

    /// Takes a queued `SurfaceViewState` to restore on `slot` after opening (`WB-10`).
    pub fn take_pending_view_restore(
        &mut self,
        slot: SlotId,
    ) -> Option<super::view_state::SurfaceViewState> {
        self.pending_view_restores.remove(&slot)
    }

    /// Number of live admitted non-closing slots in the active workspace (`WB-01`, `WB-30`).
    pub fn live_slot_count(&self) -> usize {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .map_or(0, |h| {
                h.slots
                    .values()
                    .filter(|s| s.admitted && !s.closing)
                    .count()
            })
    }

    /// Returns `true` if `resource_key` is currently hibernated in the active workspace (`WB-01`).
    pub fn is_hibernated(&self, resource_key: &str) -> bool {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .is_some_and(|h| h.hibernated.contains_key(resource_key))
    }

    pub fn is_hibernated_or_loading(&self, resource_key: &str) -> bool {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .is_some_and(|h| {
                h.hibernated.contains_key(resource_key)
                    || h.slots
                        .values()
                        .any(|s| !s.admitted && s.key == resource_key)
            })
    }

    /// Returns background workspace keys ordered MRU-first (`WB-02`).
    pub fn background_host_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .host_mru
            .iter()
            .filter(|k| self.active.as_ref() != Some(*k) && self.hosts.contains_key(*k))
            .cloned()
            .collect();
        for key in self.hosts.keys() {
            if self.active.as_ref() != Some(key) && !out.contains(key) {
                out.push(key.clone());
            }
        }
        out
    }

    /// Hibernates clean idle hidden slots exceeding `effective_max_live_slots()` (`WB-01`).
    pub fn enforce_slot_retention(&mut self) {
        let max_live = self.effective_max_live_slots();
        let Some(ws_key) = self.active.clone() else {
            return;
        };
        let Some(host) = self.hosts.get(&ws_key) else {
            return;
        };
        let visible_keys: std::collections::HashSet<&str> = host
            .state
            .layout
            .root
            .panes()
            .into_iter()
            .filter_map(|(_, k)| k)
            .collect();

        let candidates: Vec<super::retention::SlotCandidate> = host
            .slots
            .iter()
            .map(|(id, slot)| super::retention::SlotCandidate {
                id: *id,
                key: slot.key.clone(),
                visible: visible_keys.contains(slot.key.as_str()),
                admitted: slot.admitted,
                closing: slot.closing,
                dirty: slot.files.dirty,
                saving_or_busy: slot.files.saving() || slot.files.busy(),
                cloud_conflict: slot.files.cloud_conflict(),
                unflushable_draft: slot.files.has_unflushable_draft(),
                owned_by_mutation: self.mutation_owns_slot(*id),
                composing: self.composing_slots.contains(id),
                page_history: self.page_history_slots.contains(id),
            })
            .collect();

        let to_hibernate = super::retention::select_slots_to_hibernate(
            &candidates,
            &host.state.catalog.mru,
            max_live,
        );
        if to_hibernate.is_empty() {
            return;
        }
        let host = self.hosts.get_mut(&ws_key).unwrap();
        for slot_id in to_hibernate {
            let Some(mut slot) = host.slots.remove(&slot_id) else {
                continue;
            };
            // A tab whose read failed keeps its file: it is read again when
            // it shows.
            let rel = slot
                .files
                .opened()
                .map_or_else(|| slot.path.clone(), |(_, path)| path.to_path_buf());
            slot.files.pause_watch();
            let models = slot.files.take_document_models();
            self.composing_slots.remove(&slot_id);
            self.page_history_slots.remove(&slot_id);
            self.pending_view_restores.remove(&slot_id);
            if self.evicted_slot_keys.len() >= 128
                && let Some(first) = self.evicted_slot_keys.keys().next().copied()
            {
                self.evicted_slot_keys.remove(&first);
            }
            self.evicted_slot_keys
                .insert(slot_id, (ws_key.clone(), slot.key.clone()));
            host.hibernated.insert(
                slot.key,
                super::retention::HibernatedSlot {
                    path: rel,
                    failed_at_navigation: None,
                    models,
                    restored: false,
                },
            );
            self.generation += 1;
        }
    }

    /// Re-hydrates any visible pane whose editor key is currently hibernated (`WB-01`).
    fn rehydrate_visible_hibernated(&mut self, wake: &Wake) {
        if self.quitting {
            return;
        }
        let Some(ws_key) = self.active.clone() else {
            return;
        };
        let Some(host) = self.hosts.get(&ws_key) else {
            return;
        };
        let visible_keys: Vec<String> = host
            .state
            .layout
            .root
            .panes()
            .into_iter()
            .filter_map(|(_, k)| k.map(str::to_owned))
            .collect();
        for vis_key in visible_keys {
            let blocked_or_missing = {
                let host = &self.hosts[&ws_key];
                if host.slots.values().any(|s| s.key == vis_key) {
                    true
                } else if let Some(entry) = host.hibernated.get(&vis_key) {
                    entry.failed_at_navigation == Some(self.navigation)
                        || self.mutation_blocks(&entry.path)
                } else {
                    true
                }
            };
            if blocked_or_missing {
                continue;
            }
            let host = self.hosts.get_mut(&ws_key).unwrap();
            let Some(ws) = host.empty.workspace.clone() else {
                continue;
            };
            let Some(entry) = host.hibernated.remove(&vis_key) else {
                continue;
            };
            self.serial += 1;
            let mut files = Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
            files.task_scope = self.scratch.task_scope.clone();
            files.file_window = self.file_window;
            files.inherit_document_models(entry.models);
            files.begin(Intent::OpenFile(entry.path.clone()), wake);
            host.slots.insert(
                self.serial,
                Slot {
                    key: vis_key,
                    path: entry.path.clone(),
                    files,
                    admitted: false,
                    failed: false,
                    opening: self.navigation,
                    closing: false,
                    reported_error: None,
                    restored: entry.restored,
                    rehydrating: Some(entry.path),
                    drop_target: None,
                },
            );
            self.generation += 1;
        }
    }

    fn host_has_unsaved_or_busy_slots(host: &Host) -> bool {
        host.slots.values().any(|slot| {
            !slot.admitted
                || slot.closing
                || slot.files.dirty
                || slot.files.saving()
                || slot.files.busy()
                || slot.files.cloud_conflict()
                || slot.files.has_unflushable_draft()
        })
    }

    fn host_has_pending_mutations(&self, workspace_key: &str) -> bool {
        self.mutations.iter().any(|m| m.owner == workspace_key)
            || self.queued.iter().any(|q| q.owner == workspace_key)
    }

    /// Explicitly unloads a clean background project `Host` without closing the window (`WB-02`).
    /// Returns `false` if `workspace_key` is active, unknown, or owns unsaved/busy/conflicted state.
    pub fn close_background_project(&mut self, workspace_key: &str, wake: &Wake) -> bool {
        if self.quitting || self.active.as_deref() == Some(workspace_key) {
            return false;
        }
        let can_unload = self.hosts.get(workspace_key).is_some_and(|host| {
            host.metadata_loaded
                && !Self::host_has_unsaved_or_busy_slots(host)
                && !self.host_has_pending_mutations(workspace_key)
        });
        if !can_unload {
            return false;
        }
        self.persist_metadata(wake, true);
        let Some(mut host) = self.hosts.remove(workspace_key) else {
            return false;
        };
        for slot in host.slots.values_mut() {
            slot.files.pause_watch();
        }
        if let Some(ws) = host.empty.workspace.take() {
            ws.revoke();
        }
        self.host_mru.retain(|k| k != workspace_key);
        self.cloud_pool.evict_host(workspace_key);
        self.evicted_slot_keys
            .retain(|_, (ws_k, _)| ws_k != workspace_key);
        self.generation += 1;
        true
    }

    /// Unloads the oldest clean background project `Host`, if any (`WB-02`).
    pub fn close_oldest_background_project(&mut self, wake: &Wake) -> Option<String> {
        let candidates = self.background_host_candidates();
        let target = super::retention::select_background_hosts_to_unload(
            &candidates,
            &self.host_mru,
            candidates
                .iter()
                .filter(|c| !c.active)
                .count()
                .saturating_sub(1),
        )
        .into_iter()
        .next()?;
        self.close_background_project(&target, wake)
            .then_some(target)
    }

    fn background_host_candidates(&self) -> Vec<super::retention::BackgroundHostCandidate> {
        self.hosts
            .iter()
            .map(|(key, host)| super::retention::BackgroundHostCandidate {
                key: key.clone(),
                active: self.active.as_ref() == Some(key),
                loading_metadata: !host.metadata_loaded,
                has_unsaved_or_busy_slots: Self::host_has_unsaved_or_busy_slots(host),
                has_pending_mutations: self.host_has_pending_mutations(key),
            })
            .collect()
    }

    pub(super) fn enforce_background_host_limit(&mut self, wake: &Wake) {
        let max_bg = self.effective_max_background_hosts();
        let candidates = self.background_host_candidates();
        let to_unload = super::retention::select_background_hosts_to_unload(
            &candidates,
            &self.host_mru,
            max_bg,
        );
        for key in to_unload {
            let _ = self.close_background_project(&key, wake);
        }
    }
}
