//! The Explorer's model (`useProjectExplorerSession`, `useDataNodeActions`,
//! `useFileClipboard`, `explorerPins`): the project's tree as listed, its
//! expansion, selection and scroll, the file clipboard and the running
//! operation, the directory subscription, the pins, and the session kept for
//! every project the window has shown. It does no painting; the
//! [`Explorer`](super::Explorer) view reads it and turns input into its
//! commands. The shell hands it listings and operation outcomes and acts on
//! what it asks for ([`SessionEvent`]).
use super::Host;
use super::clipboard_notice::{Mode, Notice};
pub(in crate::app) use crate::file_bench::workbench::resource_operations::Operation as FileOp;
use crate::file_bench::workbench::resource_operations::Outcome;
use crate::features::settings::{ExplorerPins, FilesVisibility, PreferencesStore, observe_slice};
use crate::localization::tf;
use crate::model::Node;
use crate::model::Tree;
use crate::model::Visibility;
use crate::workspace::Workspace;
use gpui::*;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq)]
pub enum FileClipboard {
    Copy(Vec<PathBuf>),
    Cut(Vec<PathBuf>),
}

/// What the session asks of the shell.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum SessionEvent {
    /// Background revalidation changed the metadata used by document links.
    ReferencesChanged,
    /// Read a folder's children; they come back through
    /// [`ExplorerSession::children_loaded`].
    LoadChildren(PathBuf),
    /// The workbench drains and rebinds affected Working Copies without
    /// replacing their editor entities.
    ResourceOperation(FileOp),
    /// The directory subscription failed (`service.watch`'s failure), or a
    /// background reread of the root did: the shell reconnects a hosted
    /// Project whose lease ended, else its notice offers Retry.
    WatchFailed(crate::workspace::Error),
    /// A later change arrived: the subscription works again.
    WatchRecovered,
    /// The working tree changed under the granted root (the root watcher's
    /// invalidation, `.git` internals excluded): repository status is stale.
    ContentChanged,
    /// A drop-import finished: how many sources came in and how many did not.
    FilesImported {
        imported: usize,
        failed: usize,
        cloud: Option<(String, crate::documents::AuthorityKey)>,
    },
    /// A notice.
    Error(String),
}

/// A row the person activated (`onActivate`).
pub(in crate::app) enum Activation {
    /// A file: it opens in the editor.
    File(PathBuf),
    /// A folder opened or closed.
    Folder,
}

/// Target machine/workspace currently being switched to in ADE View before the
/// underlying `Workspace` finishes opening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum SwitchingTarget {
    Local(PathBuf),
    Cloud {
        project_id: String,
        label: Option<String>,
    },
    Remote {
        device_id: String,
        folder_id: String,
        label: Option<String>,
    },
}

impl SwitchingTarget {
    pub fn cloud_project(&self) -> Option<&str> {
        match self {
            Self::Cloud { project_id, .. } => Some(project_id.as_str()),
            Self::Local(_) | Self::Remote { .. } => None,
        }
    }

    pub fn into_workspace(self) -> crate::app::active_context::WorkspaceTarget {
        use crate::app::active_context::WorkspaceTarget;
        match self {
            Self::Local(root) => WorkspaceTarget::Local(root),
            Self::Cloud { project_id, .. } => WorkspaceTarget::Cloud(project_id),
            Self::Remote {
                device_id,
                folder_id,
                ..
            } => WorkspaceTarget::Remote {
                device_id,
                folder_id,
            },
        }
    }

    pub fn display_name(&self) -> Option<String> {
        match self {
            Self::Cloud { label, .. } | Self::Remote { label, .. } => {
                label.clone().filter(|s| !s.trim().is_empty())
            }
            Self::Local(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.trim().is_empty()),
        }
    }
}

/// A project the window showed before: its session, kept to come back to.
struct Retained {
    tree: Tree,
    scroll: UniformListScrollHandle,
    clipboard: Option<FileClipboard>,
    op: bool,
}

pub(in crate::app) struct ExplorerSession {
    tree: Tree,
    /// The workspace the tree lists (`None` before a folder opens).
    workspace: Option<Arc<Workspace>>,
    /// Showing the built-in fixture rows (visual captures and tests).
    fixture: bool,
    preferences: Entity<PreferencesStore>,
    scroll: UniformListScrollHandle,
    clipboard: Option<FileClipboard>,
    /// A file operation is running.
    op: bool,
    /// The running operation reports its failure above the tree
    /// (`DataWorkspace` import and move), not in a dialog.
    op_inline: bool,
    /// `operationError`: a failed import or move, shown above the tree;
    /// folder load failures stay on their own rows.
    operation_error: Option<SharedString>,
    /// Directory subscription of the shown workspace (dropped on switch).
    watch: Option<(crate::workspace::Subscription, Task<()>)>,
    /// Resource key of the workspace that currently owns `self.tree` (normally
    /// matches `self.workspace`, or points to a cached target during an
    /// optimistic 0ms warm switch).
    tree_owner: Option<String>,
    retained: std::collections::BTreeMap<String, Retained>,
    /// Secondary indexes into `retained` so switching machines restores cached
    /// trees synchronously on frame 0 before `load_workspace` arrives.
    retained_cloud: std::collections::HashMap<String, String>,
    /// Hint for offering a queued create on a cached preview. Never authorizes I/O.
    creatable: std::collections::HashSet<String>,
    retained_local: std::collections::HashMap<PathBuf, String>,
    /// Set during a cold machine/folder switch when no cached tree exists yet.
    switching_target: Option<SwitchingTarget>,
    /// Inline failure message if the active cold switch failed.
    switching_error: Option<(SwitchingTarget, String)>,
    /// Set when `begin_switch` optimistically swapped to a cached tree on
    /// frame 0 while the backing `Workspace` is rebinding/revalidating.
    preview_target: Option<SwitchingTarget>,
    refresh: std::collections::HashMap<PathBuf, Task<()>>,
    references:
        std::collections::BTreeMap<String, (u64, Arc<crate::file_bench::navigation::ReferenceIndex>)>,
    /// What the file clipboard says (`FileOperationNotice`), its
    /// generation (a later one outlives an earlier timer), and the paste or
    /// duplicate it reports when it finishes.
    notice: Option<Notice>,
    notice_generation: u64,
    clipboard_op: Option<(Mode, usize, Option<PathBuf>)>,
    /// `(parent, entry)` currently being created by `Shell::start_create` /
    /// `DialogLayer::create_untitled` so `FilesBrowser` shows immediate feedback.
    creating: Option<(PathBuf, crate::features::create_new::Entry)>,
}
impl EventEmitter<SessionEvent> for ExplorerSession {}

fn parent_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new("")).to_owned()
}
fn relative(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl ExplorerSession {
    /// An empty session, or the fixture rows for captures and tests.
    pub fn new(
        fixture: bool,
        preferences: Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Hidden files and exclude patterns refilter the tree.
        observe_slice(
            &preferences,
            |store| store.state.files.clone(),
            |s: &mut Self, files, cx| s.apply_visibility(files, cx),
            cx,
        )
        .detach();
        let mut session = Self {
            tree: if fixture {
                Tree::fixture()
            } else {
                Tree::new()
            },
            workspace: None,
            fixture,
            preferences: preferences.clone(),
            scroll: UniformListScrollHandle::new(),
            clipboard: None,
            op: false,
            op_inline: false,
            operation_error: None,
            watch: None,
            tree_owner: None,
            retained: Default::default(),
            retained_cloud: Default::default(),
            creatable: Default::default(),
            retained_local: Default::default(),
            switching_target: None,
            switching_error: None,
            preview_target: None,
            refresh: Default::default(),
            references: Default::default(),
            notice: None,
            notice_generation: 0,
            clipboard_op: None,
            creating: None,
        };
        let files = preferences.read(cx).state.files.clone();
        session.apply_visibility(&files, cx);
        session
    }
    fn apply_visibility(&mut self, files: &FilesVisibility, cx: &mut Context<Self>) {
        let visibility = Visibility {
            show_hidden: files.show_hidden_files,
            patterns: files.exclude_patterns.clone(),
        };
        if self.tree.visibility != visibility {
            self.tree.visibility = visibility;
            self.tree.rebuild();
            cx.notify();
        }
    }

    // ----------------------------------------------------------------- reads
    pub fn tree(&self) -> &Tree {
        &self.tree
    }
    pub fn retains_tree(&self, id: u64) -> bool {
        self.retained.values().any(|saved| saved.tree.id == id)
    }
    /// A cached preview has no provider until the matching lease arrives.
    pub fn workspace(&self) -> Option<&Arc<Workspace>> {
        if self.switching_target.is_some() || self.preview_target.is_some() {
            return None;
        }
        self.workspace.as_ref()
    }
    pub fn switching_target(&self) -> Option<&SwitchingTarget> {
        self.switching_target.as_ref()
    }
    pub fn switching_error(&self) -> Option<(&SwitchingTarget, &str)> {
        self.switching_error
            .as_ref()
            .map(|(t, msg)| (t, msg.as_str()))
    }
    pub fn preview_target(&self) -> Option<&SwitchingTarget> {
        self.preview_target.as_ref()
    }
    /// The `(parent, entry)` currently being created via instant create or
    /// queued while the target workspace finishes connecting.
    pub fn creating(&self) -> Option<(&Path, crate::features::create_new::Entry)> {
        self.creating
            .as_ref()
            .map(|(parent, entry)| (parent.as_path(), *entry))
    }
    pub fn set_creating(
        &mut self,
        next: Option<(PathBuf, crate::features::create_new::Entry)>,
        cx: &mut Context<Self>,
    ) {
        if self.creating != next {
            self.creating = next;
            cx.notify();
        }
    }
    /// Already-loaded children of `parent` (`""` for workspace root) so instant
    /// file creation can avoid a redundant remote `list` round-trip.
    pub fn known_children(&self, parent: &Path) -> Option<Vec<Node>> {
        self.workspace()?;
        if parent.as_os_str().is_empty() {
            Some(self.tree.roots.clone())
        } else {
            self.tree.loaded_children(parent).map(|nodes| nodes.to_vec())
        }
    }
    /// Clear cached trees for the previous sign-in. Retain local file state.
    pub fn clear_external(&mut self, cx: &mut Context<Self>) {
        self.retained_cloud.clear();
        self.creatable
            .retain(|key| self.retained_local.values().any(|v| v == key));
        self.retained
            .retain(|key, _| self.retained_local.values().any(|v| v == key));
        if self
            .workspace
            .as_ref()
            .is_some_and(|w| w.local_root().is_none())
            || matches!(
                self.switching_target
                    .as_ref()
                    .or(self.preview_target.as_ref()),
                Some(SwitchingTarget::Remote { .. } | SwitchingTarget::Cloud { .. })
            )
        {
            self.clear_workspace(cx);
        }
    }
    pub fn clear_workspace(&mut self, cx: &mut Context<Self>) {
        self.workspace = None;
        self.watch = None;
        self.refresh.clear();
        self.clipboard = None;
        self.op = false;
        self.creating = None;
        self.notice = None;
        self.operation_error = None;
        self.tree_owner = None;
        self.switching_target = None;
        self.switching_error = None;
        self.preview_target = None;
        self.tree = Tree::new();
        cx.notify();
    }
    /// What the shown workspace allows (nothing before one opens).
    pub fn capabilities(&self) -> crate::workspace::contracts::Capabilities {
        self.workspace()
            .map(|ws| ws.capabilities())
            .unwrap_or_default()
    }
    pub fn can_queue_create(&self) -> bool {
        self.preview_target.is_some()
            && self
                .tree_owner
                .as_ref()
                .is_some_and(|key| self.creatable.contains(key))
    }
    pub fn fixture(&self) -> bool {
        self.fixture
    }
    pub fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }
    pub fn clipboard(&self) -> Option<&FileClipboard> {
        self.clipboard.as_ref()
    }
    /// A file operation is running.
    pub fn busy(&self) -> bool {
        self.op
    }
    pub fn operation_error(&self) -> Option<&SharedString> {
        self.operation_error.as_ref()
    }
    /// The listed entry at `path` is a folder.
    pub fn is_folder(&self, path: &Path) -> bool {
        self.tree.is_folder(path)
    }
    /// Ensures `path` (`""` for root, or a workspace-relative folder) has its
    /// children loaded in the tree, emitting [`SessionEvent::LoadChildren`] if
    /// not yet read. Returns `true` when already loaded.
    pub fn ensure_loaded(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        if self.workspace().is_none() {
            return false;
        }
        if path.as_os_str().is_empty() || self.tree.loaded_children(path).is_some() {
            return true;
        }
        if self.tree.find(path).is_some_and(|n| n.folder) {
            cx.emit(SessionEvent::LoadChildren(path.to_path_buf()));
        }
        false
    }
    /// Retries a failed folder listing for `path`.
    pub fn retry_folder_load(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.workspace().is_some() && self.tree.retry_folder(path) {
            cx.emit(SessionEvent::LoadChildren(path.to_path_buf()));
            cx.notify();
        }
    }
    /// Metadata uses every hydrated node, including collapsed descendants.
    /// Retained editors resolve against their owner, never the active project.
    pub fn reference_context(
        &mut self,
        workspace: &Workspace,
        path: &Path,
    ) -> Option<crate::file_bench::navigation::ReferenceContext> {
        use crate::file_bench::navigation::{Document, ReferenceContext, ReferenceIndex};
        let key = |workspace: &Workspace| {
            crate::file_bench::workbench::catalog::resource_key(
                &workspace
                    .resource_id(Path::new(""))
                    .expect("workspace root"),
            )
        };
        let owner = key(workspace);
        let tree = if self.workspace.as_ref().is_some_and(|ws| key(ws) == owner) {
            &self.tree
        } else {
            &self.retained.get(&owner)?.tree
        };
        let cached = self.references.get(&owner);
        if cached.is_none_or(|(revision, _)| *revision != tree.revision) {
            fn collect(nodes: &[Node], out: &mut Vec<Document>) {
                for node in nodes {
                    if !node.folder {
                        out.push(Document {
                            path: node.path.to_string_lossy().replace('\\', "/"),
                            name: node.name.clone(),
                        });
                    }
                    collect(&node.children, out);
                }
            }
            let mut documents = Vec::new();
            collect(&tree.roots, &mut documents);
            let index = cached
                .filter(|(_, index)| index.matches(&documents))
                .map(|(_, index)| index.clone())
                .unwrap_or_else(|| Arc::new(ReferenceIndex::new(documents)));
            self.references
                .insert(owner.clone(), (tree.revision, index));
        }
        Some(ReferenceContext {
            source: path.to_string_lossy().replace('\\', "/"),
            index: self.references[&owner].1.clone(),
        })
    }

    // ------------------------------------------------------------- workspace
    fn workspace_key(ws: &Workspace) -> String {
        crate::file_bench::workbench::catalog::resource_key(
            &ws.resource_id(Path::new("")).expect("workspace root"),
        )
    }

    fn index_workspace_key(&mut self, ws: &Workspace, key: &str) {
        if ws.capabilities().create {
            self.creatable.insert(key.to_owned());
        } else {
            self.creatable.remove(key);
        }
        if let Some(target) = ws.agent_target() {
            self.retained_cloud.insert(target.project, key.to_owned());
        }
        if let Some(root) = ws.local_root() {
            self.retained_local.insert(root.to_owned(), key.to_owned());
        }
    }

    fn lookup_cached_key(&self, target: &SwitchingTarget) -> Option<String> {
        match target {
            SwitchingTarget::Cloud { project_id, .. } => {
                self.retained_cloud.get(project_id).cloned()
            }
            SwitchingTarget::Local(path) => self.retained_local.get(path).cloned(),
            SwitchingTarget::Remote { .. } => None,
        }
    }

    fn workspace_matches_target(ws: &Workspace, target: &SwitchingTarget) -> bool {
        match target {
            SwitchingTarget::Cloud { project_id, .. } => ws
                .agent_target()
                .is_some_and(|t| t.project == *project_id),
            SwitchingTarget::Local(path) => ws.local_root() == Some(path.as_path()),
            SwitchingTarget::Remote {
                device_id,
                folder_id,
                ..
            } => ws.matches_remote(device_id, folder_id),
        }
    }

    fn owns_switch_target(&self, target: &SwitchingTarget) -> bool {
        self.workspace.as_ref().is_some_and(|ws| {
            Self::workspace_matches_target(ws, target)
                && self.tree_owner.as_deref() == Some(Self::workspace_key(ws).as_str())
        })
    }

    pub(in crate::app) fn showing_target(&self, target: &SwitchingTarget) -> bool {
        self.switching_error.is_none()
            && self.switching_target.is_none()
            && self.preview_target.is_none()
            && self.owns_switch_target(target)
    }

    /// Frame-0 optimistic switch notification from `Shell`:
    /// - If `target` is already active, clears any pending switch banner.
    /// - If `target`'s tree is cached in `retained`, swaps `self.tree`
    ///   synchronously at `0ms` while the backing workspace rebinds.
    /// - Otherwise stashes the outgoing tree into `retained` and enters an
    ///   explicit `switching_target` state so the right sidebar renders a
    ///   view-matched skeleton for `target` instead of freezing on stale files.
    pub fn begin_switch(&mut self, target: SwitchingTarget, cx: &mut Context<Self>) -> bool {
        self.switching_error = None;
        if self.owns_switch_target(&target) {
            self.switching_target = None;
            self.preview_target = None;
            cx.notify();
            return true;
        }
        // Cancel reads before swapping the tree. Otherwise the old watcher
        // can issue a fresh read tagged with the *new* tree's id.
        self.refresh.clear();
        self.watch = None;
        self.creating = None;
        self.operation_error = None;
        self.op_inline = false;
        self.notice = None;
        self.clipboard_op = None;
        if let Some(ws) = self
            .workspace
            .clone()
            .filter(|ws| Self::workspace_matches_target(ws, &target))
        {
            // A → B → A before B connected. Reattach the still-authorized A.
            self.load_workspace(ws, Vec::new(), cx);
            return true;
        }
        if let Some(cached_key) = self.lookup_cached_key(&target) {
            if self.tree_owner.as_deref() == Some(cached_key.as_str()) {
                self.switching_target = None;
                self.preview_target = Some(target);
                cx.notify();
                return true;
            }
            if let Some(restored) = self.retained.remove(&cached_key) {
                let previous = Retained {
                    tree: std::mem::replace(&mut self.tree, restored.tree),
                    scroll: std::mem::replace(&mut self.scroll, restored.scroll),
                    clipboard: std::mem::replace(&mut self.clipboard, restored.clipboard),
                    op: std::mem::replace(&mut self.op, restored.op),
                };
                if let Some(owner) = self.tree_owner.replace(cached_key) {
                    self.retained.insert(owner, previous);
                }
                self.switching_target = None;
                self.preview_target = Some(target);
                self.tree.rebuild();
                let files = self.preferences.read(cx).state.files.clone();
                self.apply_visibility(&files, cx);
                cx.notify();
                return true;
            }
        }
        if let Some(owner) = self.tree_owner.take() {
            let visibility = self.tree.visibility.clone();
            let previous = Retained {
                tree: std::mem::replace(
                    &mut self.tree,
                    Tree {
                        visibility,
                        ..Tree::new()
                    },
                ),
                scroll: std::mem::replace(&mut self.scroll, UniformListScrollHandle::new()),
                clipboard: self.clipboard.take(),
                op: std::mem::replace(&mut self.op, false),
            };
            self.retained.insert(owner, previous);
        }
        self.preview_target = None;
        self.switching_target = Some(target);
        cx.notify();
        false
    }

    pub fn fail_device(
        &mut self,
        device: &str,
        folder: &str,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(
            target @ SwitchingTarget::Remote {
                device_id,
                folder_id,
                ..
            },
        ) = self.switching_target.as_ref()
            && device_id.eq_ignore_ascii_case(device)
            && folder_id.eq_ignore_ascii_case(folder)
        {
            self.switching_error = Some((target.clone(), message));
            cx.notify();
        }
    }

    /// Records an inline error if a cold switch for `project_id` failed.
    pub fn fail_switch(&mut self, project_id: &str, message: String, cx: &mut Context<Self>) {
        if let Some(target) = self
            .switching_target
            .as_ref()
            .filter(|t| t.cloud_project() == Some(project_id))
            .cloned()
        {
            self.switching_error = Some((target, message));
            cx.notify();
        }
    }

    /// Silently seeds `retained` with a speculatively pre-warmed workspace's
    /// root listing without disturbing the currently shown workspace.
    pub fn seed_retained(&mut self, workspace: &Arc<Workspace>, roots: Vec<Node>) {
        let key = Self::workspace_key(workspace);
        self.index_workspace_key(workspace, &key);
        if self.tree_owner.as_deref() == Some(key.as_str()) || self.retained.contains_key(&key) {
            return;
        }
        let visibility = self.tree.visibility.clone();
        let mut tree = Tree {
            roots,
            visibility,
            ..Tree::new()
        };
        tree.rebuild();
        self.retained.insert(
            key,
            Retained {
                tree,
                scroll: UniformListScrollHandle::new(),
                clipboard: None,
                op: false,
            },
        );
    }

    /// Restore the workspace's session, then revalidate its listings.
    pub fn load_workspace(
        &mut self,
        workspace: Arc<Workspace>,
        roots: Vec<Node>,
        cx: &mut Context<Self>,
    ) {
        let next = Self::workspace_key(&workspace);
        self.index_workspace_key(&workspace, &next);
        self.switching_target = None;
        self.switching_error = None;
        self.preview_target = None;
        if self.tree_owner.as_deref() == Some(next.as_str()) {
            // `self.tree` already holds this workspace's tree (either same active
            // workspace under a new lease, or optimistically restored by
            // `begin_switch`): rebind provider and revalidate silently.
            let same_ptr = self
                .workspace
                .as_ref()
                .is_some_and(|cur| Arc::ptr_eq(cur, &workspace));
            if !same_ptr {
                self.workspace = Some(workspace.clone());
                self.watch = None;
                if !self.fixture || cfg!(test) {
                    self.subscribe_tree(&workspace, cx);
                }
                if self.tree.roots.is_empty() && !roots.is_empty() {
                    self.tree.roots = roots;
                    self.tree.rebuild();
                } else {
                    self.refresh_loaded_folders(cx);
                }
                cx.notify();
            }
            return;
        }
        let visibility = self.tree.visibility.clone();
        // The banner belongs to the project whose operation failed.
        self.operation_error = None;
        self.op_inline = false;
        let empty = Retained {
            tree: Tree {
                roots,
                visibility,
                ..Tree::new()
            },
            scroll: UniformListScrollHandle::new(),
            clipboard: None,
            op: false,
        };
        let cached = self.retained.remove(&next);
        let revalidate = cached.is_some();
        let restored = cached.unwrap_or(empty);
        self.refresh.clear();
        let previous = Retained {
            tree: std::mem::replace(&mut self.tree, restored.tree),
            scroll: std::mem::replace(&mut self.scroll, restored.scroll),
            clipboard: std::mem::replace(&mut self.clipboard, restored.clipboard),
            op: std::mem::replace(&mut self.op, restored.op),
        };
        if let Some(owner) = self.tree_owner.replace(next) {
            self.retained.insert(owner, previous);
        }
        self.watch = None;
        if !self.fixture || cfg!(test) {
            self.subscribe_tree(&workspace, cx);
        }
        self.workspace = Some(workspace);
        self.tree.rebuild();
        let files = self.preferences.read(cx).state.files.clone();
        self.apply_visibility(&files, cx);
        self.fixture = false;
        if revalidate {
            self.refresh_loaded_folders(cx);
        }
        cx.notify();
    }
    /// Directory subscription: external changes (Agents, terminals, other
    /// apps) reread the loaded folders; one reset per coalesced burst.
    fn subscribe_tree(&mut self, workspace: &Arc<Workspace>, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded::<()>(1);
        let notify: crate::workspace::ports::Notify = Arc::new(move || {
            let _ = tx.try_send(());
        });
        let subscription = match workspace.watch_root(notify) {
            Ok(subscription) => subscription,
            // A refused subscription (the workspace's stream already ended)
            // is a failed one, with its Retry; a provider that does not
            // watch has nothing to report.
            Err(error) => {
                if error.kind != crate::workspace::ErrorKind::Unsupported {
                    cx.emit(SessionEvent::WatchFailed(error));
                }
                return;
            }
        };
        let task = cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                let alive = this.update(cx, |s, cx| {
                    use crate::workspace::ports::WatchEvent;
                    match s.watch.as_ref().and_then(|(sub, _)| sub.next()) {
                        Some(WatchEvent::Invalidated) => {
                            cx.emit(SessionEvent::WatchRecovered);
                            cx.emit(SessionEvent::ContentChanged);
                            if !s.op {
                                s.refresh_loaded_folders(cx);
                            }
                        }
                        Some(WatchEvent::Changed(paths)) => {
                            cx.emit(SessionEvent::WatchRecovered);
                            cx.emit(SessionEvent::ContentChanged);
                            if !s.op {
                                s.refresh_folders(Some(&paths), cx);
                            }
                        }
                        Some(WatchEvent::Failed(error)) => {
                            cx.emit(SessionEvent::WatchFailed(error))
                        }
                        None => {}
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        self.watch = Some((subscription, task));
    }
    /// Retry after a failed subscription: subscribe again and reread what is
    /// loaded.
    pub fn resubscribe(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace().cloned() else {
            return;
        };
        self.watch = None;
        self.subscribe_tree(&workspace, cx);
        self.refresh_loaded_folders(cx);
    }
    /// A Cloud publication: reread what is loaded (`onPublication`).
    pub fn refresh_published(&mut self, cx: &mut Context<Self>) {
        self.refresh_loaded_folders(cx);
    }
    pub(in crate::app) fn refresh_entry(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Ok(changed) = crate::workspace::contracts::RelativePath::new(path) {
            self.refresh_folders(Some(&[changed]), cx);
        }
    }
    fn refresh_loaded_folders(&mut self, cx: &mut Context<Self>) {
        self.refresh_folders(None, cx);
    }
    fn refresh_folders(
        &mut self,
        changed: Option<&[crate::workspace::contracts::RelativePath]>,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace().cloned() else {
            return;
        };
        let tree_id = self.tree.id;
        let paths = super::refresh_scope::folders(&self.tree.loaded_folders(), changed);
        for path in paths {
            let workspace = workspace.clone();
            let folder = path.clone();
            let read = cx
                .background_executor()
                .spawn(async move { workspace.list(&folder) });
            let folder = path.clone();
            let task = cx.spawn(async move |this, cx| {
                let listing = read.await;
                let _ = this.update(cx, |s, cx| {
                    crate::platform::watchdog::activity("explorer.refresh");
                    if s.tree.id != tree_id {
                        return;
                    }
                    let previous_revision = s.tree.revision;
                    match listing {
                        Ok(nodes) => s
                            .tree
                            .refresh_folders(vec![(folder.clone(), nodes)], vec![]),
                        // A background reread: never a dialog, the tree
                        // keeps what it showed, unless access was denied.
                        Err(error) if folder.as_os_str().is_empty() => {
                            s.forget_rows_when_denied(&error);
                            cx.emit(SessionEvent::WatchFailed(error))
                        }
                        Err(error) => s
                            .tree
                            .refresh_folders(vec![], vec![(folder.clone(), error.to_string())]),
                    }
                    s.refresh.remove(&folder);
                    if s.tree.revision != previous_revision {
                        cx.emit(SessionEvent::ReferencesChanged);
                        cx.notify();
                    }
                });
            });
            // Supersede only this folder's old result. Disjoint in-flight
            // reads retain their original work and may finish independently.
            self.refresh.insert(path, task);
        }
    }
    /// A folder's listing came back ([`SessionEvent::LoadChildren`]).
    pub fn children_loaded(
        &mut self,
        path: &Path,
        children: crate::workspace::Result<Vec<Node>>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace().is_none() {
            return;
        }
        match children {
            // The root reread of `retry_root`.
            Ok(nodes) if path.as_os_str().is_empty() => self.tree.refresh_children(path, nodes),
            Err(error) if path.as_os_str().is_empty() => {
                self.forget_rows_when_denied(&error);
                self.operation_error = Some(error.to_string().into())
            }
            Ok(nodes) => self.tree.attach_children(path, nodes),
            Err(error) => self.tree.fail_children(path, error.to_string()),
        }
        cx.notify();
    }
    /// A root read failed: a network failure keeps the rows shown (cached),
    /// but denied access clears them, so nothing the person may no longer
    /// read stays on screen (`DataWorkspace`).
    fn forget_rows_when_denied(&mut self, error: &crate::workspace::Error) {
        if error.kind == crate::workspace::contracts::ErrorKind::PermissionDenied {
            self.tree.refresh_children(Path::new(""), Vec::new());
        }
    }
    /// The create form made `path` in `parent`; `listing` is the parent's
    /// fresh listing (`None` when it could not be read). The new entry is
    /// selected either way.
    pub fn entry_created(
        &mut self,
        parent: &Path,
        listing: Option<Vec<Node>>,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        match listing {
            Some(nodes) if parent.as_os_str().is_empty() => {
                self.tree.refresh_children(parent, nodes)
            }
            Some(nodes) => self.tree.attach_children(parent, nodes),
            None => {}
        }
        self.tree.select(path, false, false);
        cx.notify();
    }

    // ------------------------------------------------------ expansion, focus
    /// The editor opened `path`: the selection follows it.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut changed = false;
        for parent in path.ancestors().skip(1) {
            if let Some(node) = self.tree.find_mut(parent)
                && node.folder
                && node.loaded
                && !node.expanded
            {
                node.expanded = true;
                changed = true;
            }
        }
        if changed {
            self.tree.rebuild();
        }
        self.tree.selected = path.to_path_buf();
        cx.notify();
    }
    /// `onActivate`: a folder opens or closes (read first if it never was), a
    /// file is selected to open. Nothing activates while `host` is busy, nor
    /// a fixture file.
    pub fn activate(
        &mut self,
        index: usize,
        host: &Host,
        cx: &mut Context<Self>,
    ) -> Option<Activation> {
        if host.picking || host.documents_busy || host.folder_busy {
            return None;
        }
        let item = self.tree.rows.get(index).cloned().filter(|r| !r.status)?;
        self.tree.selected = item.path.clone();
        cx.notify();
        if item.folder {
            if self.tree.toggle(&item.path) {
                cx.emit(SessionEvent::LoadChildren(item.path));
            }
            Some(Activation::Folder)
        } else {
            (!self.fixture).then_some(Activation::File(item.path))
        }
    }
    /// A click with ⌘ (toggle) or ⇧ (range), or a plain selection.
    pub fn select(&mut self, path: &Path, additive: bool, range: bool, cx: &mut Context<Self>) {
        self.tree.select(path, additive, range);
        cx.notify();
    }
    /// Expands or collapses `path`, reading it first if it never was.
    pub fn set_expanded(&mut self, path: &Path, expanded: bool, cx: &mut Context<Self>) {
        if self.tree.set_expanded(path, expanded) {
            cx.emit(SessionEvent::LoadChildren(path.to_owned()));
        }
        cx.notify();
    }
    /// `onRetryFolder`: read a failed folder again.
    pub fn retry_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.workspace().is_some() && self.tree.retry_folder(path) {
            cx.emit(SessionEvent::LoadChildren(path.to_owned()));
        }
        cx.notify();
    }

    // ------------------------------------------------------- file operations
    pub fn set_clipboard(&mut self, clipboard: FileClipboard, cx: &mut Context<Self>) {
        let (cut, count) = match &clipboard {
            FileClipboard::Copy(paths) => (false, paths.len()),
            FileClipboard::Cut(paths) => (true, paths.len()),
        };
        self.clipboard = Some(clipboard);
        self.show_notice(Notice::Selected { cut, count }, cx);
        cx.notify();
    }
    /// Copy Item: kept for Paste here, and, for a folder on this computer,
    /// put on the system's file clipboard so Finder pastes the files too.
    pub fn copy(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if let Some(ws) = self
            .workspace
            .as_ref()
            .filter(|ws| ws.local_root().is_some())
        {
            let absolute: Vec<PathBuf> = paths.iter().filter_map(|p| ws.absolute(p).ok()).collect();
            crate::platform::file_pasteboard::write(&absolute);
        }
        self.set_clipboard(FileClipboard::Copy(paths), cx)
    }
    /// The clipboard's notice, while it shows.
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }
    pub fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
    }
    /// Shows `notice`, gone after its lifetime unless a later one replaced it.
    fn show_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice_generation += 1;
        let generation = self.notice_generation;
        if let Some(lifetime) = notice.lifetime() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(lifetime).await;
                let _ = this.update(cx, |s, cx| {
                    if s.notice_generation == generation {
                        s.notice = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.notice = Some(notice);
        cx.notify();
    }
    /// A paste or duplicate starts: it says so until it finishes.
    fn start_clipboard_op(
        &mut self,
        mode: Mode,
        count: usize,
        target: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.clipboard_op = Some((mode, count, target));
        self.show_notice(Notice::Working { mode, count }, cx);
    }
    pub fn run_op(&mut self, op: FileOp, cx: &mut Context<Self>) {
        if self.op || self.workspace().is_none() {
            return;
        }
        self.refresh.clear();
        self.op = true;
        // `DataWorkspace`: import and move clear the previous operation error
        // and report their own failure above the tree.
        self.op_inline = matches!(op, FileOp::Move(..) | FileOp::Import(..));
        if self.op_inline {
            self.operation_error = None;
        }
        cx.emit(SessionEvent::ResourceOperation(op));
        cx.notify();
    }
    pub fn operation_failed(&mut self, cx: &mut Context<Self>) {
        self.op = false;
        self.op_inline = false;
        // A paste that never ran says nothing more.
        if self.clipboard_op.take().is_some() {
            self.notice = None;
        }
        cx.notify();
    }
    pub fn finish_op(&mut self, owner: &str, outcome: Outcome, cx: &mut Context<Self>) {
        let is_active = self.tree_owner.as_deref() == Some(owner);
        if is_active {
            self.carry_pins(&outcome.moved, &outcome.removed, cx);
        }
        let inline = is_active && std::mem::take(&mut self.op_inline);
        // A paste or duplicate reports in its notice, not a dialog.
        let reported = if is_active {
            self.clipboard_op.take()
        } else {
            None
        };
        let tree = if is_active {
            self.op = false;
            Some(&mut self.tree)
        } else if let Some(saved) = self.retained.get_mut(owner) {
            saved.op = false;
            Some(&mut saved.tree)
        } else {
            None
        };
        if let Some(tree) = tree {
            for (from, to) in &outcome.moved {
                tree.rebind(from, to);
            }
            for path in &outcome.removed {
                tree.remove_selection(path);
            }
            let mut read = Vec::with_capacity(outcome.listings.len());
            for (folder, listing) in outcome.listings {
                match listing {
                    Ok(nodes) => read.push((folder, nodes)),
                    Err(error) => cx.emit(SessionEvent::Error(error.to_string())),
                }
            }
            if !read.is_empty() {
                tree.refresh_folders(read, vec![]);
            }
            if let Some(path) = outcome.select {
                tree.select(&path, false, false);
            }
        }
        let mut cloud_import = false;
        if is_active && let Some((imported, failed)) = outcome.import {
            let cloud = self
                .workspace
                .as_ref()
                .and_then(|ws| ws.agent_target())
                .map(|t| {
                    (
                        t.project,
                        crate::documents::AuthorityKey::from_binding(&t.binding),
                    )
                });
            cloud_import = cloud.is_some();
            cx.emit(SessionEvent::FilesImported {
                imported,
                failed,
                cloud,
            });
        }
        if let Some((mode, count, target)) = reported {
            let notice = match outcome.error {
                Some(detail) => Notice::Failed { detail },
                None => Notice::Done {
                    mode,
                    count,
                    target,
                },
            };
            self.show_notice(notice, cx);
        } else if cloud_import {
            // The drop's notice counts what was skipped.
        } else if let Some(error) = outcome.error.clone()
            && inline
        {
            self.operation_error = Some(error.into());
        } else if let Some(error) = outcome.error {
            cx.emit(SessionEvent::Error(tf(
                "workspace.node.error.operationFailedDetail",
                &[("detail", error.into())],
            )));
        }
        cx.notify();
    }
    /// `onRetryFolder(null)`: dismiss the operation error and reread the root.
    pub fn retry_root(&mut self, cx: &mut Context<Self>) {
        self.operation_error = None;
        if self.workspace.is_some() {
            cx.emit(SessionEvent::LoadChildren(PathBuf::new()));
        }
        cx.notify();
    }
    /// Into a folder: what was copied is copied there, what was cut moves.
    pub fn paste_into(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        if self.op {
            return;
        }
        let into = (!target.as_os_str().is_empty()).then(|| target.clone());
        match self.clipboard.clone() {
            Some(FileClipboard::Copy(paths)) => {
                self.start_clipboard_op(Mode::Copy, paths.len(), into, cx);
                self.run_op(FileOp::Copy(paths, target), cx)
            }
            Some(FileClipboard::Cut(paths)) => {
                self.clipboard = None;
                self.start_clipboard_op(Mode::Move, paths.len(), into, cx);
                self.run_op(FileOp::Move(paths, target), cx)
            }
            None => {}
        }
    }
    /// The rename dialog's answer.
    pub fn rename(&mut self, path: PathBuf, name: String, cx: &mut Context<Self>) {
        self.run_op(FileOp::Rename { path, name }, cx);
    }
    pub fn duplicate(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !paths.is_empty() && !self.op {
            self.start_clipboard_op(Mode::Duplicate, paths.len(), None, cx);
            self.run_op(FileOp::Duplicate(paths), cx);
        }
    }
    /// Entries dragged onto `target`: those already there, or onto
    /// themselves, stay.
    pub fn move_into(&mut self, paths: &[PathBuf], target: &Path, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths
            .iter()
            .filter(|p| !target.starts_with(p) && parent_of(p) != target)
            .cloned()
            .collect();
        if !paths.is_empty() {
            self.run_op(FileOp::Move(paths, target.to_owned()), cx)
        }
    }

    // ------------------------------------------------------------------ pins
    /// `getExplorerPinsProjectKey`: the project's folder, or its Cloud
    /// storage.
    fn pins_key(&self) -> Option<String> {
        let workspace = self.workspace()?;
        Some(match workspace.local_root() {
            Some(root) => root.to_string_lossy().into_owned(),
            None => workspace
                .resource_id(Path::new(""))
                .ok()?
                .storage
                .as_str()
                .to_owned(),
        })
    }
    /// This project's pins (`Preferences::explorer_pins`, shared by its
    /// windows).
    pub fn pins(&self, cx: &App) -> ExplorerPins {
        self.pins_key()
            .and_then(|key| {
                self.preferences
                    .read(cx)
                    .state
                    .explorer_pins
                    .get(&key)
                    .cloned()
            })
            .unwrap_or_default()
    }
    /// `path` can be pinned: one file of a project.
    pub fn pinnable(&self, path: &Path) -> bool {
        !self.tree.is_folder(path) && self.pins_key().is_some()
    }
    fn change_pins(&self, change: impl FnOnce(&mut ExplorerPins), cx: &mut App) {
        let Some(key) = self.pins_key() else {
            return;
        };
        self.preferences
            .update(cx, |p, cx| p.change(|p| p.change_pins(&key, change), cx));
    }
    /// The node menu's Pin / Unpin.
    pub fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        let path = relative(path);
        self.change_pins(|pins| pins.toggle(&path), cx);
    }
    /// The tree folds away under the pins, or comes back.
    pub fn set_files_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.change_pins(|pins| pins.set_files_collapsed(collapsed), cx);
    }
    /// A file operation's moves and deletions carry their pins.
    fn carry_pins(&self, moved: &[(PathBuf, PathBuf)], removed: &[PathBuf], cx: &mut App) {
        let mut pins = self.pins(cx);
        let mut changed = false;
        for (from, to) in moved {
            changed |= pins.rebase(&relative(from), &relative(to));
        }
        for path in removed {
            changed |= pins.remove_under(&relative(path));
        }
        if changed {
            self.change_pins(|stored| *stored = pins, cx);
        }
    }
}

/// Dev-capture scenario steps (`PUPPYONE_CAPTURE_SCENARIO`); `false` while
/// a step cannot run yet.
#[cfg(feature = "dev-capture")]
impl ExplorerSession {
    pub fn capture_select(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        if self.tree.index_of(path).is_none() {
            return false;
        }
        self.tree.select(path, false, false);
        cx.notify();
        true
    }
    /// Done once `path` shows expanded (its listing may still be loading).
    pub fn capture_expand(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.tree.index_of(path) else {
            return false;
        };
        if self.tree.rows[index].expanded {
            return true;
        }
        self.set_expanded(path, true, cx);
        false
    }
}

/// Tests look inside.
#[cfg(test)]
impl ExplorerSession {
    pub fn tree_mut(&mut self) -> &mut Tree {
        &mut self.tree
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workspace/integration/po_app/app/explorer/session/tests.rs"]
mod integration_tests;
