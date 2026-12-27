//! Cached explorer projection. Capability-scoped I/O lives in workspace.rs;
//! selecting a row never supplies an arbitrary path to the editor.
//! Visibility and display-name rules mirror `data-workspace/explorer.ts` and
//! `shared-ui/data/explorer/explorerVisibleModel.ts`.
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Process-wide, so a replaced tree never reuses a revision.
static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

pub const MAX_DIRECTORY_ENTRIES: usize =
    crate::workspace::contracts::Limits::LOCAL.directory_entries;

#[derive(Clone, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Node {
    pub name: String,
    pub folder: bool,
    pub expanded: bool,
    pub children: Vec<Node>,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub loaded: bool,
    /// File byte size when known (`None` for folders or providers without size metadata).
    #[serde(skip)]
    pub size: Option<u64>,
    /// Last modification time in Unix epoch milliseconds, when provided.
    #[serde(skip)]
    pub modified_ms: Option<i64>,
    /// Last failed child read (`tree-folder-error`); cleared by a successful load.
    #[serde(skip)]
    pub error: Option<String>,
    /// Whether an unloaded folder is known to be empty (`None` when unknown).
    #[serde(skip)]
    pub empty: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    pub expanded: bool,
    pub depth: usize,
    /// Name without its matched extension (`getExplorerDisplayName`).
    pub display: String,
    /// Extension shown only when a sibling shares the same primary name.
    pub extension: Option<String>,
    /// The read failure of the folder this status row stands under.
    pub error: Option<String>,
    /// `ExplorerVisibleMetaRow` with `retryPath`: the failed folder's own
    /// line under it (error text and Retry). Its `path` is synthetic and
    /// never selected, opened or dragged; [`Row::status_of`] names the folder.
    pub status: bool,
}
impl Row {
    /// The folder a status row reports on.
    pub fn status_of(&self) -> Option<&Path> {
        self.status.then(|| self.path.parent()).flatten()
    }
}
/// A status row's path: a child no real entry can have.
fn status_path(folder: &Path) -> PathBuf {
    if folder.as_os_str().is_empty() {
        PathBuf::from("\u{0}error")
    } else {
        let mut s = folder.as_os_str().to_os_string();
        s.push("/\u{0}error");
        PathBuf::from(s)
    }
}

/// `DEFAULT_EXPLORER_EXCLUDE_PATTERNS`: what the Explorer hides unless hidden
/// files are shown.
pub const DEFAULT_EXCLUDE_PATTERNS: [&str; 6] = [
    "**/.git",
    "**/.puppyone",
    "**/.svn",
    "**/.hg",
    "**/.DS_Store",
    "**/Thumbs.db",
];
/// Explorer visibility (`createExplorerDataPort`): with hidden files shown no
/// filtering applies; otherwise exclude patterns (bare names match anywhere).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visibility {
    pub show_hidden: bool,
    pub patterns: Vec<String>,
}
impl Visibility {
    /// Pre-normalizes exclude globs once per batch traversal so large directory
    /// rebuilds and Finder views avoid re-normalizing every pattern per entry.
    pub(crate) fn normalized_patterns(&self) -> Vec<String> {
        if self.show_hidden {
            return Vec::new();
        }
        self.patterns
            .iter()
            .filter_map(|raw| {
                let pattern = raw.trim().replace('\\', "/");
                let pattern = pattern.trim_start_matches('/');
                if pattern.is_empty() {
                    return None;
                }
                if pattern.contains('/') {
                    Some(pattern.to_owned())
                } else {
                    Some(format!("**/{pattern}"))
                }
            })
            .collect()
    }

    pub(crate) fn excluded_with(patterns: &[String], path: &Path) -> bool {
        if patterns.is_empty() {
            return false;
        }
        let lossy = path.to_string_lossy();
        let text: std::borrow::Cow<'_, str> = if lossy.contains('\\') {
            std::borrow::Cow::Owned(lossy.replace('\\', "/"))
        } else {
            lossy
        };
        patterns
            .iter()
            .any(|target| crate::formats::glob(target, &text))
    }

    pub fn excluded(&self, path: &Path) -> bool {
        if self.show_hidden {
            return false;
        }
        let patterns = self.normalized_patterns();
        Self::excluded_with(&patterns, path)
    }
}

pub struct Tree {
    pub roots: Vec<Node>,
    pub rows: Vec<Row>,
    /// Active row (`activePath`).
    pub selected: PathBuf,
    /// Multi-selection (`selectedPaths`), always containing `selected` when set.
    pub selection: BTreeSet<PathBuf>,
    /// Range anchor for Shift selection.
    pub anchor: Option<PathBuf>,
    pub visibility: Visibility,
    /// Changes whenever `rows` is rebuilt (the Explorer's motion keys on it).
    pub revision: u64,
    /// Identifies this tree: a replaced tree (another project, the first
    /// load) is new content, not a disclosure.
    pub id: u64,
}

impl Tree {
    /// A committed move changes addresses, not disclosure/selection state.
    pub fn rebind(&mut self, from: &Path, to: &Path) {
        fn detach(nodes: &mut Vec<Node>, from: &Path) -> Option<Node> {
            if let Some(index) = nodes.iter().position(|n| n.path == from) {
                return Some(nodes.remove(index));
            }
            nodes
                .iter_mut()
                .find_map(|node| detach(&mut node.children, from))
        }
        fn path(value: &mut PathBuf, from: &Path, to: &Path) {
            if let Ok(rest) = value.strip_prefix(from) {
                *value = if rest.as_os_str().is_empty() {
                    to.into()
                } else {
                    to.join(rest)
                };
            }
        }
        fn nodes(entries: &mut [Node], from: &Path, to: &Path) {
            for node in entries {
                path(&mut node.path, from, to);
                node.name = node
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                nodes(&mut node.children, from, to);
            }
        }
        if let Some(mut node) = detach(&mut self.roots, from) {
            nodes(std::slice::from_mut(&mut node), from, to);
            let parent = to.parent().unwrap_or(Path::new(""));
            if parent.as_os_str().is_empty() {
                self.roots.push(node);
            } else if let Some(destination) = self.find_mut(parent) {
                destination.children.push(node);
            }
        }
        path(&mut self.selected, from, to);
        self.selection = self
            .selection
            .iter()
            .cloned()
            .map(|mut p| {
                path(&mut p, from, to);
                p
            })
            .collect();
        if let Some(anchor) = &mut self.anchor {
            path(anchor, from, to);
        }
        // Rebinding changes the projection even if the following provider
        // listings exactly match the already moved in-memory nodes.
        self.rebuild();
    }
    pub fn remove_selection(&mut self, path: &Path) {
        self.selection.retain(|p| !p.starts_with(path));
        if self.selected.starts_with(path) {
            self.selected = PathBuf::new();
        }
        if self.anchor.as_ref().is_some_and(|p| p.starts_with(path)) {
            self.anchor = None;
        }
    }
    /// Revalidate previously read folders when restoring an Explorer session.
    /// Parent-first reads let removed subtrees disappear before child results.
    pub fn loaded_folders(&self) -> Vec<PathBuf> {
        fn visit(nodes: &[Node], paths: &mut Vec<PathBuf>) {
            for node in nodes.iter().filter(|n| n.folder && n.loaded) {
                paths.push(node.path.clone());
                visit(&node.children, paths);
            }
        }
        let mut paths = vec![PathBuf::new()];
        visit(&self.roots, &mut paths);
        paths
    }
    pub fn new() -> Self {
        Self {
            roots: vec![],
            rows: vec![],
            selected: PathBuf::new(),
            selection: BTreeSet::new(),
            anchor: None,
            visibility: Visibility::default(),
            revision: 0,
            id: NEXT_REVISION.fetch_add(1, Ordering::Relaxed),
        }
    }
    pub fn fixture() -> Self {
        let mut roots: Vec<Node> = serde_json::from_str(include_str!("../../../../fixtures/tree.json"))
            .expect("checked-in fixture");
        fn bind(nodes: &mut [Node], base: &Path) {
            for n in nodes {
                n.path = base.join(&n.name);
                n.loaded = true;
                bind(&mut n.children, &n.path);
            }
        }
        bind(&mut roots, Path::new(""));
        let mut tree = Self {
            roots,
            selected: PathBuf::from("document/puppyone-desktop/architecture/02-native-shell.md"),
            ..Self::new()
        };
        tree.rebuild();
        tree
    }
    pub fn rebuild(&mut self) {
        fn visit(nodes: &[Node], depth: usize, patterns: &[String], rows: &mut Vec<Row>) {
            let visible: Vec<&Node> = nodes
                .iter()
                .filter(|n| !Visibility::excluded_with(patterns, &n.path))
                .collect();
            let names: Vec<(String, Option<String>)> = visible
                .iter()
                .map(|n| crate::file_kind::display_name(&n.name, n.folder))
                .collect();
            // Siblings sharing a primary name show their extensions: count
            // each key once (a folder holds up to 2,000 entries).
            let keys: Vec<String> = names
                .iter()
                .map(|(display, _)| display.trim().to_lowercase())
                .collect();
            let mut counts: HashMap<&str, usize> = HashMap::with_capacity(keys.len());
            for key in &keys {
                *counts.entry(key.as_str()).or_default() += 1;
            }
            for ((n, (display, extension)), key) in visible.iter().zip(&names).zip(&keys) {
                let shared = counts[key.as_str()] > 1;
                rows.push(Row {
                    path: n.path.clone(),
                    name: n.name.clone(),
                    folder: n.folder,
                    expanded: n.expanded,
                    depth,
                    display: display.clone(),
                    extension: if shared { extension.clone() } else { None },
                    error: None,
                    status: false,
                });
                if n.expanded {
                    // `buildExplorerVisibleRows`: the failure first, then
                    // whatever children are still known.
                    if let Some(error) = &n.error {
                        rows.push(Row {
                            path: status_path(&n.path),
                            name: String::new(),
                            folder: false,
                            expanded: false,
                            depth: depth + 1,
                            display: error.clone(),
                            extension: None,
                            error: Some(error.clone()),
                            status: true,
                        });
                    }
                    visit(&n.children, depth + 1, patterns, rows);
                }
            }
        }
        let patterns = self.visibility.normalized_patterns();
        self.rows.clear();
        visit(&self.roots, 0, &patterns, &mut self.rows);
        self.revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
        if !self.selection.is_empty() {
            let shown: HashSet<&Path> = self.rows.iter().map(|r| r.path.as_path()).collect();
            self.selection.retain(|p| shown.contains(p.as_path()));
        }
    }
    pub fn find_mut(&mut self, path: &Path) -> Option<&mut Node> {
        fn find<'a>(nodes: &'a mut [Node], path: &Path) -> Option<&'a mut Node> {
            for n in nodes {
                if n.path == path {
                    return Some(n);
                }
                if let Some(found) = find(&mut n.children, path) {
                    return Some(found);
                }
            }
            None
        }
        find(&mut self.roots, path)
    }
    /// Children of `path` when it is the root or an already loaded folder.
    pub fn loaded_children(&self, path: &Path) -> Option<&[Node]> {
        fn find<'a>(nodes: &'a [Node], path: &Path) -> Option<&'a [Node]> {
            for n in nodes {
                if n.path == path {
                    return (n.folder && n.loaded).then_some(n.children.as_slice());
                }
                if let Some(found) = find(&n.children, path) {
                    return Some(found);
                }
            }
            None
        }
        if path.as_os_str().is_empty() {
            Some(self.roots.as_slice())
        } else {
            find(&self.roots, path)
        }
    }
    /// Visibility-filtered, Finder-sorted (folders first, case-insensitive name)
    /// immediate children of `path` (`""` for root or any loaded folder).
    /// Returns `true` when `node` is a folder known to have zero visible
    /// children. Unloaded folders with unknown occupancy (`empty == None`)
    /// default to `false` (populated) so remote folders never falsely look empty.
    pub fn folder_empty(&self, node: &Node) -> bool {
        if !node.folder {
            return false;
        }
        if node.loaded {
            self.visible_children(&node.path)
                .is_some_and(|children| children.is_empty())
        } else {
            node.empty == Some(true)
        }
    }

    pub fn visible_children(&self, path: &Path) -> Option<Vec<&Node>> {
        let children = self.loaded_children(path)?;
        let patterns = self.visibility.normalized_patterns();
        let mut keyed: Vec<(String, &Node)> = children
            .iter()
            .filter(|n| !Visibility::excluded_with(&patterns, &n.path))
            .map(|n| (n.name.to_lowercase(), n))
            .collect();
        keyed.sort_by(|(a_low, a), (b_low, b)| {
            b.folder
                .cmp(&a.folder)
                .then_with(|| a_low.cmp(b_low))
                .then_with(|| a.name.cmp(&b.name))
        });
        Some(keyed.into_iter().map(|(_, n)| n).collect())
    }
    /// Read-only lookup of a node at `path`.
    pub fn find(&self, path: &Path) -> Option<&Node> {
        fn search<'a>(nodes: &'a [Node], path: &Path) -> Option<&'a Node> {
            for n in nodes {
                if n.path == path {
                    return Some(n);
                }
                if let Some(found) = search(&n.children, path) {
                    return Some(found);
                }
            }
            None
        }
        search(&self.roots, path)
    }
    pub fn attach_children(&mut self, path: &Path, children: Vec<Node>) {
        if let Some(node) = self.find_mut(path).filter(|node| node.folder) {
            node.children = children;
            node.loaded = true;
            node.expanded = true;
            node.error = None;
        }
        self.rebuild();
    }
    /// A child read failed: the folder stays open and shows the failure on
    /// its own line beneath it, with Retry (`folderErrors`, `onRetryFolder`).
    pub fn fail_children(&mut self, path: &Path, error: String) {
        if let Some(node) = self.find_mut(path).filter(|node| node.folder) {
            node.expanded = true;
            node.error = Some(error);
        }
        self.rebuild();
    }
    /// `onRetryFolder`: forget the failure and read the folder again.
    pub fn retry_folder(&mut self, path: &Path) -> bool {
        let Some(node) = self.find_mut(path).filter(|node| node.folder) else {
            return false;
        };
        node.error = None;
        node.expanded = true;
        self.rebuild();
        true
    }
    /// Replace a folder's children after a mutation without changing its
    /// expansion; descendants that were loaded keep their own children.
    pub fn refresh_children(&mut self, path: &Path, children: Vec<Node>) {
        if self.replace_children(path, children) {
            self.rebuild();
        }
    }
    /// Rereads of several folders (parent first) and the folders whose
    /// reread failed, projected once.
    pub fn refresh_folders(
        &mut self,
        listings: Vec<(PathBuf, Vec<Node>)>,
        failed: Vec<(PathBuf, String)>,
    ) {
        let mut changed = false;
        for (path, children) in listings {
            changed |= self.replace_children(&path, children);
        }
        for (path, error) in failed {
            if let Some(node) = self.find_mut(&path) {
                changed |= node.error.as_ref() != Some(&error);
                node.error = Some(error);
            }
        }
        if changed {
            self.rebuild();
        }
    }
    fn replace_children(&mut self, path: &Path, mut children: Vec<Node>) -> bool {
        // The old listing is dropped: its loaded subtrees move into the
        // entries that are still there instead of being copied.
        fn carry(old: Vec<Node>, new: &mut [Node]) -> bool {
            let changed = old.len() != new.len()
                || old.iter().zip(new.iter()).any(|(o, n)| {
                    o.path != n.path
                        || o.name != n.name
                        || o.folder != n.folder
                        || o.size != n.size
                        || o.modified_ms != n.modified_ms
                        || o.empty != n.empty
                });
            let mut old: HashMap<(PathBuf, bool), Node> = old
                .into_iter()
                .map(|o| ((o.path.clone(), o.folder), o))
                .collect();
            for n in new {
                if let Some(o) = old.remove(&(n.path.clone(), n.folder)) {
                    n.expanded = o.expanded;
                    n.loaded = o.loaded;
                    n.children = o.children;
                    n.error = o.error;
                }
            }
            changed
        }
        if path.as_os_str().is_empty() {
            let changed = carry(std::mem::take(&mut self.roots), &mut children);
            self.roots = children;
            changed
        } else if let Some(node) = self.find_mut(path).filter(|n| n.folder) {
            let changed = carry(std::mem::take(&mut node.children), &mut children)
                || !node.loaded
                || node.error.is_some();
            node.children = children;
            node.loaded = true;
            node.error = None;
            changed
        } else {
            false
        }
    }
    pub fn toggle(&mut self, path: &Path) -> bool {
        let load = if let Some(n) = self.find_mut(path) {
            if !n.folder {
                return false;
            }
            if !n.loaded && !n.expanded {
                // Admission first, expansion second: never project a temporary
                // empty subtree while the filesystem worker is still reading.
                true
            } else {
                n.expanded = !n.expanded;
                false
            }
        } else {
            false
        };
        if !load {
            self.rebuild();
        }
        load
    }
    pub fn set_expanded(&mut self, path: &Path, expanded: bool) -> bool {
        let Some(n) = self.find_mut(path).filter(|n| n.folder) else {
            return false;
        };
        if expanded && !n.loaded {
            return true;
        }
        n.expanded = expanded;
        self.rebuild();
        false
    }
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|r| r.path == path)
    }
    /// `getSelectionIntent`: plain click selects one, ⌘ toggles, ⇧ extends.
    pub fn select(&mut self, path: &Path, additive: bool, range: bool) {
        if range && let Some(anchor) = self.anchor.clone() {
            let (Some(a), Some(b)) = (self.index_of(&anchor), self.index_of(path)) else {
                return;
            };
            let (lo, hi) = (a.min(b), a.max(b));
            if !additive {
                self.selection.clear();
            }
            for row in &self.rows[lo..=hi] {
                self.selection.insert(row.path.clone());
            }
        } else if additive {
            if !self.selection.remove(path) {
                self.selection.insert(path.to_owned());
            }
            self.anchor = Some(path.to_owned());
        } else {
            self.selection.clear();
            self.selection.insert(path.to_owned());
            self.anchor = Some(path.to_owned());
        }
        self.selected = path.to_owned();
    }
    /// Top-level selected paths (descendants of a selected folder collapse into it).
    pub fn selected_roots(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> =
            if self.selection.is_empty() && !self.selected.as_os_str().is_empty() {
                vec![self.selected.clone()]
            } else {
                self.selection.iter().cloned().collect()
            };
        paths.sort();
        let all = paths.clone();
        paths.retain(|p| !all.iter().any(|q| q != p && p.starts_with(q)));
        paths
    }
    pub fn is_folder(&self, path: &Path) -> bool {
        self.find(path).is_some_and(|n| n.folder)
    }
}
impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workspace/unit/po_contracts/model.rs"]
mod unit_tests;

#[cfg(all(test, feature = "perf-bench"))]
#[path = "../../../../tests/performance/workspace/bench/po_contracts/model.rs"]
mod perf_bench_tests;
