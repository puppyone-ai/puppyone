//! Port of `desktop-agent-presence/agentChangedFilesStore.ts`,
//! `observeAgentChangedFiles.ts` and `useAgentFileReview.ts`: the files an
//! in-app Agent changed in a live turn stay marked in the Explorer until the
//! person views them. Unread file indicators, not a transcript or a second
//! Git status.
//!
//! - [`TurnWatch`] reads one chat's controller state and says what to mark
//!   when a live turn settles; a history replayed on attach marks nothing.
//! - [`AgentChangedFiles`] keeps the marks per project root (at most
//!   [`MAX_PATHS`]), persisted across launches, and the reviews requested
//!   by opening a file.
use crate::agent::contract::dto::Activity;
use crate::agent::contract::session_port::AgentControllerState;
use crate::features::session_ports::{
    AgentSessionController, resolve_agent_workspace_provider_path,
};
use gpui::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

/// `MAX_PATHS`: the oldest marks of a root give way beyond it.
pub const MAX_PATHS: usize = 5_000;
/// The persisted store key prefix (`puppyone.desktop.agent-changed-files.v1:`).
const STORE_PREFIX: &str = "agent-changed-files.v1:";

/// What one observation asks of the store.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A live turn settled: these files changed.
    Mark(String, Vec<String>),
    /// The Agent deleted this file: nothing is left to view.
    Forget(String, String),
}

/// `observeAgentChangedFiles`: the turns of one chat that ran while it was
/// watched. Main may coalesce a short turn into one frame, so a terminal
/// turn new since the first snapshot, or one a local submission started,
/// counts too; the first snapshot of a session (its history) never does.
#[derive(Default)]
pub struct TurnWatch {
    identity: Option<(String, String)>,
    live: HashMap<String, LiveTurn>,
    finished: HashSet<String>,
    local_submissions: HashSet<String>,
    terminal_baseline: HashSet<String>,
}
#[derive(Default)]
struct LiveTurn {
    paths: BTreeSet<String>,
    removed: HashSet<String>,
}
impl TurnWatch {
    fn watch(&mut self, turn: &str) {
        if !self.finished.contains(turn) && !self.live.contains_key(turn) {
            self.live.insert(turn.to_owned(), LiveTurn::default());
        }
    }
    /// One published state of a chat in `root`.
    pub fn observe(&mut self, root: &str, state: &AgentControllerState) -> Vec<Change> {
        if let Some(intent) = &state.pending_intent {
            self.local_submissions.insert(intent.id.clone());
        }
        let (Some(session), Some(control)) = (&state.session, &state.control) else {
            return vec![];
        };
        let identity = (session.id.clone(), control.session_epoch.clone());
        let first = self.identity.as_ref() != Some(&identity);
        if first {
            self.identity = Some(identity);
            self.live.clear();
            self.finished.clear();
            self.terminal_baseline = control.terminal_turns.iter().cloned().collect();
        }
        if let Some(active) = control.execution.active_turn_id.as_deref() {
            self.watch(active);
        }
        for turn in &control.terminal_turns {
            if !first && !self.terminal_baseline.contains(turn) {
                self.watch(turn);
            }
            self.terminal_baseline.insert(turn.clone());
        }
        for command in &control.commands {
            if command.kind == "start"
                && let Some(turn) = command.target_turn_id.as_deref()
                && self.local_submissions.remove(&command.command_id)
            {
                self.watch(turn);
            }
        }
        if self.live.is_empty() {
            return vec![];
        }
        let mut changes = vec![];
        for turn in &state.projection.turns {
            let Some(pending) = self.live.get_mut(&turn.id) else {
                continue;
            };
            let mut activities: Vec<&Activity> = state
                .projection
                .activities
                .iter()
                .map(AsRef::as_ref)
                .filter(|a| a.turn_id.as_deref() == Some(turn.id.as_str()))
                .collect();
            activities.sort_by_key(|a| a.sequence);
            for activity in activities {
                for (path, deleted) in successful_changes(activity) {
                    let Some(path) = resolve_agent_workspace_provider_path(root, &path) else {
                        continue;
                    };
                    if deleted {
                        pending.paths.remove(&path);
                        if pending.removed.insert(format!("{}:{path}", activity.id)) {
                            changes.push(Change::Forget(root.to_owned(), path));
                        }
                    } else {
                        pending.paths.insert(path);
                    }
                }
            }
            if matches!(turn.status.as_str(), "completed" | "failed" | "interrupted") {
                let done = self.live.remove(&turn.id).unwrap_or_default();
                self.finished.insert(turn.id.clone());
                changes.push(Change::Mark(
                    root.to_owned(),
                    done.paths.into_iter().collect(),
                ));
            }
        }
        changes
    }
}

/// `successfulChanges`: the files a finished activity wrote or deleted. A
/// change with no lines either way is no change unless it made, moved or
/// renamed the file; without a diff only a classified file change counts.
fn successful_changes(activity: &Activity) -> Vec<(String, bool)> {
    if !matches!(activity.status.as_str(), "completed" | "succeeded") {
        return vec![];
    }
    let changes = activity.detail.records("changes");
    if !changes.is_empty() {
        return changes
            .into_iter()
            .filter_map(|change| {
                let path = change.text("path")?;
                let kind = change.text("kind").unwrap_or_default();
                if matches!(kind, "delete" | "remove") {
                    return Some((path.to_owned(), true));
                }
                let none = |key: &str| change.finite(key) == Some(0.);
                let quiet = none("additions") && none("deletions") && !change.is_true("truncated");
                (!quiet || matches!(kind, "add" | "create" | "move" | "rename"))
                    .then(|| (path.to_owned(), false))
            })
            .collect();
    }
    match activity.detail.text("path") {
        Some(path) if activity.kind == "file-change" => vec![(path.to_owned(), false)],
        _ => vec![],
    }
}

/// `rootKey`: one spelling per project root.
pub fn root_key(root: &Path) -> String {
    let key = root.to_string_lossy().replace('\\', "/");
    match key.strip_suffix('/') {
        Some(trimmed) if !trimmed.is_empty() => trimmed.to_owned(),
        _ => key,
    }
}
fn normalize(path: &Path) -> Option<String> {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.trim_matches('/');
    (!path.is_empty() && !path.split('/').any(|part| part == ".." || part.is_empty()))
        .then(|| path.to_owned())
}

#[derive(Default)]
struct Root {
    /// Workspace-relative path → the revision that marked it.
    entries: BTreeMap<String, u64>,
    /// Its saved marks were read (a save before would lose them).
    loaded: bool,
    /// Changed before they were: saved once they are.
    dirty: bool,
}

/// `AgentChangedFilesStore`, shared by every window of the app.
pub struct AgentChangedFiles {
    roots: HashMap<String, Root>,
    /// `requestReview`: the revision a file had when the person opened it.
    reviews: HashMap<(String, String), u64>,
    revision: u64,
    storage: Option<Storage>,
}
struct Storage {
    tx: std::sync::mpsc::SyncSender<crate::platform::ui_state_store::ResultEvent>,
    wake: crate::wake::Wake,
}
struct Shared(Entity<AgentChangedFiles>, async_channel::Sender<Change>);
impl Global for Shared {}

/// Starts the store every window shares, persisted unless under test.
pub fn init(cx: &mut App) {
    if cx.has_global::<Shared>() {
        return;
    }
    let persist = !cfg!(test);
    let entity = cx.new(|cx| AgentChangedFiles::new(persist, cx));
    let (tx, rx) = async_channel::unbounded::<Change>();
    cx.set_global(Shared(entity.clone(), tx));
    let weak = entity.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(change) = rx.recv().await {
            if weak
                .update(cx, |store, cx| store.apply(change, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}
pub fn store(cx: &App) -> Option<Entity<AgentChangedFiles>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}
/// `observeController`: every chat a project's registry makes is watched
/// for the files its live turns change.
pub fn observer(cx: &App) -> impl Fn(&AgentSessionController) + 'static {
    let sink = cx.try_global::<Shared>().map(|shared| shared.1.clone());
    move |controller| {
        let Some(sink) = sink.clone() else {
            return;
        };
        let root = controller.workspace_root().to_owned();
        let watch = Rc::new(std::cell::RefCell::new(TurnWatch::default()));
        // The listener lives as long as the controller's state.
        let _ = controller.subscribe_state(Rc::new(move |state| {
            for change in watch.borrow_mut().observe(&root, state) {
                let _ = sink.try_send(change);
            }
        }));
    }
}

impl AgentChangedFiles {
    pub fn new(persist: bool, cx: &mut Context<Self>) -> Self {
        let storage = persist.then(|| {
            let (wake, rx) = crate::wake::Wake::channel();
            let (tx, results) = std::sync::mpsc::sync_channel(16);
            cx.spawn(async move |this, cx| {
                while rx.recv().await.is_ok() {
                    let alive = this.update(cx, |s, cx| {
                        while let Ok(result) = results.try_recv() {
                            s.stored(result, cx);
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
            Storage { tx, wake }
        });
        Self {
            roots: HashMap::new(),
            reviews: HashMap::new(),
            revision: crate::platform::agent_activity::now_millis(),
            storage,
        }
    }
    fn apply(&mut self, change: Change, cx: &mut Context<Self>) {
        match change {
            Change::Mark(root, paths) => self.mark(&root, &paths, cx),
            Change::Forget(root, path) => self.forget(&root, Path::new(&path), cx),
        }
    }
    fn root(&mut self, root: &str) -> &mut Root {
        let key = root_key(Path::new(root));
        if !self.roots.contains_key(&key) {
            if let Some(storage) = &self.storage {
                crate::platform::ui_state_store::load(
                    PathBuf::from(format!("{STORE_PREFIX}{key}")),
                    storage.tx.clone(),
                    storage.wake.clone(),
                );
            }
            let loaded = self.storage.is_none();
            self.roots.insert(
                key.clone(),
                Root {
                    loaded,
                    ..Root::default()
                },
            );
        }
        self.roots.get_mut(&key).expect("inserted")
    }
    /// Reads `root`'s saved marks if it was never read.
    pub fn load(&mut self, root: &Path) {
        self.root(&root.to_string_lossy());
    }
    /// `has`: `path` is marked, or for a folder anything under it is; the
    /// project's root (`""`) holds anything marked.
    pub fn has(&self, root: &Path, path: &Path, folder: bool) -> bool {
        let Some(root) = self.roots.get(&root_key(root)) else {
            return false;
        };
        if folder && path.as_os_str().is_empty() {
            return !root.entries.is_empty();
        }
        let Some(path) = normalize(path) else {
            return false;
        };
        if !folder {
            return root.entries.contains_key(&path);
        }
        let prefix = format!("{path}/");
        root.entries
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(entry, _)| entry.starts_with(&prefix))
    }
    /// `version`: the revision that marked `path`.
    pub fn version(&self, root: &Path, path: &Path) -> Option<u64> {
        let root = self.roots.get(&root_key(root))?;
        root.entries.get(&normalize(path)?).copied()
    }
    /// `requestReview`: the person opened `path` (from the tree, the pins, an
    /// Agent's change or another pane); once it shows, what it showed then is
    /// viewed, and a later change stays marked.
    pub fn request_review(&mut self, root: &Path, path: &Path) {
        if let (Some(version), Some(relative)) = (self.version(root, path), normalize(path)) {
            self.reviews.insert((root_key(root), relative), version);
        }
    }
    /// `useAgentFileReview`: `path` shows in the editor, so the revision the
    /// person asked to see (else the current one) is viewed.
    pub fn viewed(&mut self, root: &Path, path: &Path, cx: &mut Context<Self>) {
        let Some(relative) = normalize(path) else {
            return;
        };
        let key = (root_key(root), relative.clone());
        let expected = self
            .reviews
            .get(&key)
            .copied()
            .or_else(|| self.version(root, path));
        let Some(expected) = expected else {
            return;
        };
        let entries = &mut self.root(&key.0).entries;
        if entries.get(&relative) != Some(&expected) {
            return;
        }
        entries.remove(&relative);
        self.reviews.remove(&key);
        self.publish(&key.0, cx);
    }
    /// `mark`: the files a live turn changed, newest last.
    pub fn mark(&mut self, root: &str, paths: &[String], cx: &mut Context<Self>) {
        let mut revision = self.revision;
        let entries = &mut self.root(root).entries;
        let mut changed = false;
        for path in paths.iter().filter_map(|p| normalize(Path::new(p))) {
            revision += 1;
            entries.insert(path, revision);
            changed = true;
        }
        while entries.len() > MAX_PATHS {
            let oldest = entries
                .iter()
                .min_by_key(|(_, revision)| **revision)
                .map(|(path, _)| path.clone());
            if let Some(oldest) = oldest {
                entries.remove(&oldest);
            }
        }
        self.revision = revision;
        if changed {
            self.publish(&root_key(Path::new(root)), cx);
        }
    }
    /// Deleted (by the Agent or the person): `path` and what was under it
    /// leave, so no folder stays marked for a file that is gone.
    pub fn forget(&mut self, root: &str, path: &Path, cx: &mut Context<Self>) {
        let Some(path) = normalize(path) else {
            return;
        };
        let prefix = format!("{path}/");
        let entries = &mut self.root(root).entries;
        let before = entries.len();
        entries.retain(|entry, _| *entry != path && !entry.starts_with(&prefix));
        if entries.len() != before {
            self.publish(&root_key(Path::new(root)), cx);
        }
    }
    /// A move carries its marks to the new place.
    pub fn moved(&mut self, root: &str, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (normalize(from), normalize(to)) else {
            return;
        };
        let prefix = format!("{from}/");
        let entries = &mut self.root(root).entries;
        let carried: Vec<(String, u64)> = entries
            .iter()
            .filter(|(entry, _)| **entry == from || entry.starts_with(&prefix))
            .map(|(entry, revision)| (format!("{to}{}", &entry[from.len()..]), *revision))
            .collect();
        if carried.is_empty() {
            return;
        }
        entries.retain(|entry, _| *entry != from && !entry.starts_with(&prefix));
        entries.extend(carried);
        self.publish(&root_key(Path::new(root)), cx);
    }
    fn publish(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.roots.get_mut(key)
            && !root.loaded
        {
            root.dirty = true;
        } else if let Some(storage) = &self.storage
            && let Some(root) = self.roots.get(key)
        {
            let mut entries: Vec<(&String, &u64)> = root.entries.iter().collect();
            entries.sort_by_key(|(_, revision)| **revision);
            let value = serde_json::to_value(entries).unwrap_or_default();
            crate::platform::ui_state_store::save(
                PathBuf::from(format!("{STORE_PREFIX}{key}")),
                value,
                storage.tx.clone(),
                storage.wake.clone(),
            );
        }
        cx.notify();
    }
    /// A root's saved marks arrived: marks made meanwhile stay newer.
    fn stored(
        &mut self,
        result: crate::platform::ui_state_store::ResultEvent,
        cx: &mut Context<Self>,
    ) {
        use crate::platform::ui_state_store::ResultEvent;
        let ResultEvent::Loaded(path, result) = result else {
            return;
        };
        let Some(key) = path.to_str().and_then(|p| p.strip_prefix(STORE_PREFIX)) else {
            return;
        };
        let saved: Vec<(String, u64)> = result
            .ok()
            .flatten()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        let mut revision = self.revision;
        let root = self.roots.entry(key.to_owned()).or_default();
        root.loaded = true;
        let start = saved.len().saturating_sub(MAX_PATHS);
        for (path, version) in saved.into_iter().skip(start) {
            if let Some(path) = normalize(Path::new(&path)) {
                revision = revision.max(version);
                root.entries.entry(path).or_insert(version);
            }
        }
        let dirty = std::mem::take(&mut root.dirty);
        self.revision = revision;
        if dirty {
            self.publish(key, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "agent_changes_tests.rs"]
mod component_tests;
