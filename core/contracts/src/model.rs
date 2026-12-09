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
        let mut roots: Vec<Node> = serde_json::from_str(include_str!("../../../fixtures/tree.json"))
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
    /// `DataWorkspace`'s active-path sync: the document opened elsewhere
    /// (a pane, a link, an Agent's change) becomes the active row. Its
    /// ancestors open, and the selection resets to it unless it already
    /// holds it, so a command right after never acts on the rows selected
    /// before. Returns the first ancestor that was never read: the reveal
    /// goes on once its listing arrives.
    pub fn reveal(&mut self, path: &Path) -> Option<PathBuf> {
        let mut changed = false;
        let mut unread = None;
        let ancestors: Vec<PathBuf> = path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .collect();
        for parent in ancestors.iter().rev() {
            let Some(node) = self.find_mut(parent).filter(|n| n.folder) else {
                break;
            };
            if !node.loaded {
                // A failed read stays on its own row; the reveal stops there.
                if node.error.is_none() {
                    unread = Some(parent.clone());
                }
                break;
            }
            if !node.expanded {
                node.expanded = true;
                changed = true;
            }
        }
        if changed {
            self.rebuild();
        }
        if !self.selection.contains(path) {
            self.selection.clear();
            self.selection.insert(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
        self.selected = path.to_owned();
        unread
    }
    /// `getSelectionIntent`: plain click selects one, ⌘ toggles, ⇧ extends.
    /// A range starts at the anchor, else at the active row, else at `path`
    /// itself, and never takes a folder's status line.
    pub fn select(&mut self, path: &Path, additive: bool, range: bool) {
        if range {
            let Some(b) = self.index_of(path) else {
                return;
            };
            let a = [self.anchor.as_deref(), Some(self.selected.as_path())]
                .into_iter()
                .flatten()
                .find_map(|from| self.index_of(from))
                .unwrap_or(b);
            let (lo, hi) = (a.min(b), a.max(b));
            if !additive {
                self.selection.clear();
            }
            for row in self.rows[lo..=hi].iter().filter(|row| !row.status) {
                self.selection.insert(row.path.clone());
            }
            if self.anchor.is_none() {
                self.anchor = Some(path.to_owned());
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
mod unit_tests {
    use super::*;
    /// `createEditorNodeIndex`: a nested Explorer node and its folder are
    /// found by their paths, a missing path is not.
    #[test]
    fn nested_nodes_are_found_by_their_path() {
        let mut t = Tree::fixture();
        let nested = "document/puppyone-desktop/architecture/02-native-shell.md";
        assert_eq!(
            t.find_mut(Path::new(nested)).map(|n| n.name.clone()),
            Some("02-native-shell.md".into())
        );
        assert!(t.find_mut(Path::new("document")).is_some());
        assert!(t.is_folder(Path::new("document")));
        assert!(t.is_folder(Path::new("document/puppyone-desktop/architecture")));
        assert!(!t.is_folder(Path::new(nested)));
        assert!(t.find_mut(Path::new("missing.md")).is_none());
        // Collapsing an ancestor removes descendants from `rows`, but `is_folder`
        // must still recognize hydrated nested folders (e.g. for FilesBrowser).
        t.toggle(Path::new("document"));
        assert!(!t.rows.iter().any(|r| r.depth > 0));
        assert!(t.is_folder(Path::new("document/puppyone-desktop/architecture")));
        assert!(!t.is_folder(Path::new(nested)));
    }
    #[test]
    fn collapsed_children_are_not_in_projection() {
        let mut t = Tree::fixture();
        let count = t.rows.len();
        assert!(!t.toggle(Path::new("document")));
        assert!(t.rows.len() < count);
        assert!(!t.rows.iter().any(|r| r.depth > 0));
        t.toggle(Path::new("document"));
        assert_eq!(t.rows.len(), count);
    }
    #[test]
    fn failed_folder_read_stays_on_its_row_until_a_retry_succeeds() {
        let mut tree = Tree {
            roots: vec![Node {
                name: "folder".into(),
                path: "folder".into(),
                folder: true,
                ..Default::default()
            }],
            ..Tree::new()
        };
        tree.rebuild();
        assert!(tree.toggle(Path::new("folder")));
        tree.fail_children(Path::new("folder"), "denied".into());
        // The folder stays open; its failure is the line beneath it.
        assert_eq!(tree.rows.len(), 2);
        assert!(tree.rows[0].expanded);
        assert!(!tree.rows[0].status);
        assert!(tree.rows[1].status);
        assert_eq!(tree.rows[1].depth, 1);
        assert_eq!(tree.rows[1].error.as_deref(), Some("denied"));
        assert_eq!(tree.rows[1].status_of(), Some(Path::new("folder")));
        assert_eq!(tree.index_of(Path::new("folder")), Some(0));
        // Collapsing hides it; Retry reads again and success clears it.
        assert!(!tree.toggle(Path::new("folder")));
        assert_eq!(tree.rows.len(), 1);
        assert!(tree.retry_folder(Path::new("folder")));
        tree.attach_children(Path::new("folder"), vec![]);
        assert_eq!(tree.rows.len(), 1);
        assert!(tree.rows[0].expanded);
    }
    #[test]
    fn first_expansion_waits_for_loaded_children_and_empty_has_no_fake_row() {
        let mut tree = Tree {
            roots: vec![Node {
                name: "folder".into(),
                path: "folder".into(),
                folder: true,
                ..Default::default()
            }],
            ..Tree::new()
        };
        tree.rebuild();
        assert!(tree.toggle(Path::new("folder")));
        assert!(!tree.rows[0].expanded);
        tree.attach_children(Path::new("folder"), vec![]);
        assert!(tree.rows[0].expanded);
        assert_eq!(tree.rows.len(), 1);
        assert!(!tree.toggle(Path::new("folder")));
        assert!(!tree.rows[0].expanded);
    }
    #[test]
    fn refreshing_folders_keeps_loaded_subtrees_and_drops_removed_entries() {
        let node = |path: &str, folder: bool| Node {
            name: Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into(),
            path: path.into(),
            folder,
            ..Default::default()
        };
        let mut tree = Tree {
            roots: vec![node("a", true), node("b", true), node("gone.md", false)],
            ..Tree::new()
        };
        tree.rebuild();
        tree.attach_children(
            Path::new("a"),
            vec![node("a/x", true), node("a/y.md", false)],
        );
        tree.attach_children(Path::new("a/x"), vec![node("a/x/deep.md", false)]);
        tree.select(Path::new("gone.md"), false, false);
        tree.select(Path::new("a/y.md"), true, false);
        tree.refresh_folders(
            vec![
                (
                    PathBuf::new(),
                    vec![node("a", true), node("b", true), node("new.md", false)],
                ),
                (
                    "a".into(),
                    vec![
                        node("a/x", true),
                        node("a/y.md", false),
                        node("a/z.md", false),
                    ],
                ),
            ],
            // A failed reread under a refreshed parent still shows.
            vec![("a/x".into(), "denied".into())],
        );
        let paths: Vec<_> = tree.rows.iter().map(|r| r.path.to_str().unwrap()).collect();
        assert_eq!(
            paths,
            [
                "a",
                "a/x",
                "a/x/\u{0}error",
                "a/x/deep.md",
                "a/y.md",
                "a/z.md",
                "b",
                "new.md"
            ]
        );
        assert!(
            tree.find_mut(Path::new("a/x"))
                .is_some_and(|n| n.loaded && n.expanded)
        );
        // A selection whose row went away is dropped; the rest stays.
        assert_eq!(
            tree.selection.iter().collect::<Vec<_>>(),
            [Path::new("a/y.md")]
        );
    }
    #[test]
    fn missing_and_file_rows_do_not_request_directory_work() {
        let mut t = Tree::fixture();
        assert!(!t.toggle(Path::new("missing")));
        assert!(!t.toggle(Path::new("README.md")));
    }
    /// TS explorerTreeReconciliation: identity is the projection revision in
    /// Rust, and loaded/expanded state survives only while the entry is a folder.
    #[test]
    fn unchanged_relisting_preserves_projection_and_folder_replacement_drops_descendants() {
        let node = |path: &str, folder| Node {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            folder,
            ..Default::default()
        };
        let mut tree = Tree {
            roots: vec![node("docs", true), node("other", true)],
            ..Tree::new()
        };
        tree.attach_children(Path::new("docs"), vec![node("docs/a.md", false)]);
        tree.attach_children(Path::new("other"), vec![]);
        tree.select(Path::new("docs/a.md"), false, false);
        let revision = tree.revision;
        let anchor = tree.anchor.clone();
        tree.refresh_folders(
            vec![
                (
                    PathBuf::new(),
                    vec![node("docs", true), node("other", true)],
                ),
                ("docs".into(), vec![node("docs/a.md", false)]),
            ],
            vec![],
        );
        assert_eq!(
            tree.revision, revision,
            "unchanged listings must not restart motion"
        );
        assert_eq!(tree.anchor, anchor);
        assert!(tree.selection.contains(Path::new("docs/a.md")));
        assert!(tree.find_mut(Path::new("other")).unwrap().expanded);
        tree.refresh_children(
            Path::new(""),
            vec![node("docs", false), node("other", true)],
        );
        assert_ne!(tree.revision, revision);
        assert!(
            tree.find_mut(Path::new("docs"))
                .unwrap()
                .children
                .is_empty()
        );
        assert!(!tree.rows.iter().any(|r| r.path == Path::new("docs/a.md")));
        assert!(tree.selection.is_empty());
        assert!(tree.find_mut(Path::new("other")).unwrap().expanded);
    }
    #[test]
    fn empty_refresh_loads_a_folder_and_success_clears_only_its_error() {
        let mut tree = Tree {
            roots: vec![Node {
                name: "empty".into(),
                path: "empty".into(),
                folder: true,
                ..Default::default()
            }],
            ..Tree::new()
        };
        let revision = tree.revision;
        tree.refresh_children(Path::new("empty"), vec![]);
        assert!(tree.find_mut(Path::new("empty")).unwrap().loaded);
        assert_ne!(tree.revision, revision);
        tree.fail_children(Path::new("empty"), "denied".into());
        let revision = tree.revision;
        tree.refresh_children(
            Path::new(""),
            vec![Node {
                name: "empty".into(),
                path: "empty".into(),
                folder: true,
                ..Default::default()
            }],
        );
        assert_eq!(tree.revision, revision);
        assert_eq!(
            tree.find_mut(Path::new("empty")).unwrap().error.as_deref(),
            Some("denied")
        );
        tree.refresh_children(Path::new("empty"), vec![]);
        assert!(tree.find_mut(Path::new("empty")).unwrap().error.is_none());
        assert!(!tree.rows.iter().any(|r| r.status));
    }
    #[test]
    fn visibility_display_names_and_selection_follow_the_product() {
        let node = |name: &str, folder: bool| Node {
            name: name.into(),
            path: name.into(),
            folder,
            loaded: true,
            ..Default::default()
        };
        let mut tree = Tree {
            roots: vec![
                node(".git", true),
                node(".DS_Store", false),
                node("notes.md", false),
                node("notes.txt", false),
                node("README.md", false),
            ],
            visibility: Visibility {
                show_hidden: false,
                patterns: DEFAULT_EXCLUDE_PATTERNS.map(String::from).to_vec(),
            },
            ..Tree::new()
        };
        tree.rebuild();
        let names: Vec<_> = tree.rows.iter().map(|r| r.display.as_str()).collect();
        assert_eq!(names, ["notes", "notes", "README"]);
        assert_eq!(tree.rows[0].extension.as_deref(), Some("md"));
        assert_eq!(tree.rows[2].extension, None);
        tree.visibility.show_hidden = true;
        tree.rebuild();
        assert_eq!(tree.rows.len(), 5);
        tree.select(Path::new("notes.md"), false, false);
        tree.select(Path::new("README.md"), false, true);
        assert_eq!(tree.selection.len(), 3);
        tree.select(Path::new("notes.txt"), true, false);
        assert_eq!(tree.selected_roots().len(), 2);
    }
    /// `DataWorkspace`: the active path from outside resets a selection that
    /// does not hold it, keeps one that does, opens read ancestors and names
    /// the first unread one.
    #[test]
    fn revealing_the_open_document_replaces_a_stale_selection_and_opens_its_folders() {
        let mut t = Tree::fixture();
        let nested = Path::new("document/puppyone-desktop/architecture/03-workspace.md");
        t.select(Path::new("Cargo.toml"), false, false);
        t.select(Path::new("README.md"), true, false);
        t.toggle(Path::new("document"));
        assert!(t.index_of(nested).is_none());
        assert_eq!(t.reveal(nested), None);
        assert!(t.index_of(nested).is_some());
        assert_eq!(t.selected_roots(), vec![nested.to_path_buf()]);
        assert_eq!(t.anchor.as_deref(), Some(nested));
        // A selection that already holds the document stays.
        t.select(Path::new("README.md"), true, false);
        t.reveal(nested);
        assert_eq!(t.selection.len(), 2);
        // An unread ancestor is named; the rest waits for its listing.
        let mut tree = Tree {
            roots: vec![Node {
                name: "a".into(),
                path: "a".into(),
                folder: true,
                ..Default::default()
            }],
            ..Tree::new()
        };
        tree.rebuild();
        assert_eq!(tree.reveal(Path::new("a/b/c.md")), Some(PathBuf::from("a")));
        tree.attach_children(
            Path::new("a"),
            vec![Node {
                name: "b".into(),
                path: "a/b".into(),
                folder: true,
                ..Default::default()
            }],
        );
        assert_eq!(
            tree.reveal(Path::new("a/b/c.md")),
            Some(PathBuf::from("a/b"))
        );
        tree.fail_children(Path::new("a/b"), "denied".into());
        assert_eq!(tree.reveal(Path::new("a/b/c.md")), None);
    }
    /// `activateNode` with a range: no anchor falls back to the active row,
    /// and a folder's status line is never part of it.
    #[test]
    fn a_range_starts_at_the_active_row_and_skips_status_lines() {
        let node = |path: &str, folder: bool| Node {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            folder,
            loaded: !folder,
            ..Default::default()
        };
        let mut tree = Tree {
            roots: vec![
                node("a.md", false),
                node("broken", true),
                node("z.md", false),
            ],
            ..Tree::new()
        };
        tree.rebuild();
        assert!(tree.toggle(Path::new("broken")));
        tree.fail_children(Path::new("broken"), "denied".into());
        assert_eq!(tree.rows.len(), 4);
        // The open document is active; nothing was clicked yet.
        tree.reveal(Path::new("a.md"));
        tree.anchor = None;
        tree.select(Path::new("z.md"), false, true);
        assert_eq!(
            tree.selected_roots(),
            ["a.md", "broken", "z.md"].map(PathBuf::from).to_vec()
        );
        assert!(tree.selection.iter().all(|p| tree.find(p).is_some()));
    }
}

#[cfg(all(test, feature = "perf-bench"))]
mod perf_bench_tests {
    use super::*;

    /// A project with a wide folder open (`node_modules`-like) and a few
    /// nested ones: what one watcher burst costs the foreground.
    /// `cargo test --release -p po-contracts --features perf-bench model::perf_bench_tests::tree_refresh_cost -- --nocapture`
    #[test]
    fn tree_refresh_cost() {
        let entries = |base: &Path, count: usize| -> Vec<Node> {
            (0..count)
                .map(|i| {
                    let name = if i % 3 == 0 {
                        format!("package-{i}")
                    } else {
                        format!("file-{}.{}", i / 2, if i % 2 == 0 { "md" } else { "js" })
                    };
                    Node {
                        path: base.join(&name),
                        folder: i % 3 == 0,
                        name,
                        ..Default::default()
                    }
                })
                .collect()
        };
        let mut tree = Tree {
            visibility: Visibility {
                show_hidden: false,
                patterns: DEFAULT_EXCLUDE_PATTERNS.map(String::from).to_vec(),
            },
            ..Tree::new()
        };
        tree.roots = entries(Path::new(""), 40);
        tree.roots.push(Node {
            name: "node_modules".into(),
            path: "node_modules".into(),
            folder: true,
            ..Default::default()
        });
        tree.rebuild();
        let wide = PathBuf::from("node_modules");
        tree.attach_children(&wide, entries(&wide, MAX_DIRECTORY_ENTRIES));
        let nested: Vec<PathBuf> = (0..30)
            .map(|i| wide.join(format!("package-{}", i * 3)))
            .collect();
        for path in &nested {
            tree.attach_children(path, entries(path, 200));
        }
        let listings: Vec<(PathBuf, Vec<Node>)> = tree
            .loaded_folders()
            .into_iter()
            .map(|path| {
                let count = match path.as_os_str().len() {
                    0 => 40,
                    _ if path == wide => MAX_DIRECTORY_ENTRIES,
                    _ => 200,
                };
                let mut nodes = entries(&path, count);
                if path.as_os_str().is_empty() {
                    nodes.push(Node {
                        name: "node_modules".into(),
                        path: wide.clone(),
                        folder: true,
                        ..Default::default()
                    });
                }
                (path, nodes)
            })
            .collect();
        let started = std::time::Instant::now();
        tree.rebuild();
        let rebuild = started.elapsed();
        let started = std::time::Instant::now();
        tree.refresh_folders(listings, vec![]);
        let refresh = started.elapsed();
        println!(
            "rows {} · rebuild {rebuild:?} · refresh of {} folders {refresh:?}",
            tree.rows.len(),
            nested.len() + 2
        );
    }
}
