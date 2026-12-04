//! Pure navigation state machine, recursive tree search, long-path breadcrumb
//! collapsing, and Finder display formatters for the ADE View right-sidebar
//! `Files` browser (`ade-drawer-cleanup/v3.1.html`).
//!
//! Kept completely free of GPUI/window dependencies so history traversal,
//! external-deletion fallback, long-path collapsing, search hits, responsive
//! grid column math, and human date/size formatting can be exhaustively
//! unit-tested.
use crate::model::Tree;
use chrono::{DateTime, Datelike as _, Local, TimeZone as _, Timelike as _};
use std::path::{Path, PathBuf};

const MAX_HISTORY: usize = 64;
const MAX_SEARCH_HITS: usize = 80;

/// Per-drawer Finder folder navigation state (resets automatically whenever the
/// active workspace / computer changes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BrowserNav {
    tree_id: u64,
    /// Workspace-relative folder path (`""` for workspace root).
    pub current: PathBuf,
    back: Vec<PathBuf>,
    fwd: Vec<PathBuf>,
}

impl BrowserNav {
    /// Synchronizes navigation against the current [`Tree`].
    ///
    /// - A new `tree.id` (switched computer or project) resets path and history.
    /// - If `current` vanished after an external delete/rename, climbs to the
    ///   nearest existing ancestor folder (or root).
    ///
    /// Returns `true` when navigation state changed.
    pub fn sync_tree(&mut self, tree: &Tree) -> bool {
        if self.tree_id != tree.id {
            self.tree_id = tree.id;
            let changed =
                !self.current.as_os_str().is_empty() || !self.back.is_empty() || !self.fwd.is_empty();
            self.current.clear();
            self.back.clear();
            self.fwd.clear();
            return changed;
        }
        if !self.current.as_os_str().is_empty()
            && !tree.find(&self.current).is_some_and(|n| n.folder)
        {
            let mut ancestor = self.current.parent().unwrap_or(Path::new("")).to_path_buf();
            while !ancestor.as_os_str().is_empty()
                && !tree.find(&ancestor).is_some_and(|n| n.folder)
            {
                ancestor = ancestor.parent().unwrap_or(Path::new("")).to_path_buf();
            }
            self.current = ancestor;
            self.fwd.clear();
            return true;
        }
        false
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.fwd.is_empty()
    }

    /// Navigates to `target`, pushing the previous folder onto `back` and
    /// clearing `fwd`. Returns `false` if already at `target`.
    pub fn go(&mut self, target: PathBuf) -> bool {
        if target == self.current {
            return false;
        }
        let prev = std::mem::replace(&mut self.current, target);
        self.back.push(prev);
        if self.back.len() > MAX_HISTORY {
            self.back.remove(0);
        }
        self.fwd.clear();
        true
    }

    /// Steps backward one folder in history.
    pub fn go_back(&mut self) -> Option<PathBuf> {
        let prev = self.back.pop()?;
        let old = std::mem::replace(&mut self.current, prev);
        self.fwd.push(old);
        if self.fwd.len() > MAX_HISTORY {
            self.fwd.remove(0);
        }
        Some(self.current.clone())
    }

    /// Steps forward one folder in history.
    pub fn go_forward(&mut self) -> Option<PathBuf> {
        let next = self.fwd.pop()?;
        let old = std::mem::replace(&mut self.current, next);
        self.back.push(old);
        if self.back.len() > MAX_HISTORY {
            self.back.remove(0);
        }
        Some(self.current.clone())
    }

    /// Toolbar heading: root name in `Tree` mode or at root, otherwise the
    /// active subfolder's display name.
    pub fn folder_title(&self, root_name: &str, tree_mode: bool) -> String {
        if tree_mode || self.current.as_os_str().is_empty() {
            return root_name.to_owned();
        }
        self.current
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| root_name.to_owned())
    }

    /// Folder path segments beneath the workspace root as `(label, relative_path)`.
    pub fn breadcrumbs(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let mut acc = PathBuf::new();
        for comp in self.current.components() {
            if let std::path::Component::Normal(part) = comp {
                acc.push(part);
                out.push((part.to_string_lossy().into_owned(), acc.clone()));
            }
        }
        out
    }

    /// Label shown on the `< {folder}` button in the Preview return bar.
    pub fn preview_return_label(
        &self,
        opened_path: &Path,
        root_name: &str,
        tree_mode: bool,
    ) -> String {
        if tree_mode {
            return root_name.to_owned();
        }
        if !self.current.as_os_str().is_empty() {
            return self.folder_title(root_name, false);
        }
        opened_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| root_name.to_owned())
    }
}

/// Result of collapsing a deep breadcrumb trail (`v3.1.html` "路径太长").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CollapsedBreadcrumbs {
    /// Leading ancestor segments collapsed into the clickable `…` menu
    /// (empty when the full trail fits).
    pub hidden: Vec<(String, PathBuf)>,
    /// Always-visible trailing segments (at least `[parent, current]` when
    /// collapsed, or the full `[root, ...]` trail when short).
    pub visible: Vec<(String, PathBuf)>,
}

/// Collapses `[root_name, ...crumbs]` into `… › parent › current` whenever the
/// full trail exceeds `max_visible` segments (matching `v3.1.html` `C2`).
pub(super) fn collapse_breadcrumbs(
    root_name: &str,
    crumbs: &[(String, PathBuf)],
    max_visible: usize,
) -> CollapsedBreadcrumbs {
    let mut all = Vec::with_capacity(1 + crumbs.len());
    all.push((root_name.to_owned(), PathBuf::new()));
    all.extend(crumbs.iter().cloned());
    let keep = max_visible.max(2);
    if all.len() <= keep {
        return CollapsedBreadcrumbs {
            hidden: Vec::new(),
            visible: all,
        };
    }
    let split = all.len() - 2;
    let visible = all.split_off(split);
    CollapsedBreadcrumbs {
        hidden: all,
        visible,
    }
}

/// Flat, non-recursive projection of one child entry in the active folder.
///
/// Unlike [`crate::model::Node`] (which owns a recursive `children: Vec<Node>`
/// subtree), [`BrowserEntry`] holds only the display fields needed by Grid and
/// List rows and is materialized once per `(tree.id, tree.revision, folder)`
/// inside [`DirectoryCache`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BrowserEntry {
    pub path: PathBuf,
    pub name: String,
    /// Preformatted debug selector (`ade-files-item:<path>`).
    pub selector: String,
    pub folder: bool,
    /// True when `folder` is known to contain zero visible entries (`v1.2.3`).
    pub folder_empty: bool,
    /// Preformatted human file size (`"42 KB"`), empty for folders.
    pub size_text: String,
    pub modified_ms: Option<i64>,
}

/// Revision-keyed projection cache for the active folder's visible children.
///
/// Prevents per-frame glob filtering, sorting, and recursive `Node` subtree
/// cloning during 60–120 Hz scrolling and hover repaints.
#[derive(Clone, Debug, Default)]
pub(super) struct DirectoryCache {
    key: Option<(u64, u64, PathBuf)>,
    pub loaded: bool,
    pub error: Option<String>,
    pub entries: Vec<BrowserEntry>,
    #[cfg(test)]
    pub rebuilds: usize,
}

impl DirectoryCache {
    /// Synchronizes the cached entries against `(tree.id, tree.revision, folder)`.
    /// Returns `true` when the cache was rebuilt.
    pub fn sync(&mut self, tree: &Tree, folder: &Path) -> bool {
        if let Some((tid, rev, cached_folder)) = &self.key
            && *tid == tree.id
            && *rev == tree.revision
            && cached_folder.as_path() == folder
        {
            return false;
        }
        self.key = Some((tree.id, tree.revision, folder.to_path_buf()));
        self.error = (!folder.as_os_str().is_empty())
            .then(|| tree.find(folder).and_then(|n| n.error.clone()))
            .flatten();
        match tree.visible_children(folder) {
            None => {
                self.loaded = false;
                self.entries.clear();
            }
            Some(children) => {
                self.loaded = true;
                self.entries.clear();
                self.entries.reserve(children.len());
                for node in children {
                    let selector = format!("ade-files-item:{}", node.path.to_string_lossy());
                    let size_text = if node.folder {
                        String::new()
                    } else {
                        node.size.map(format_byte_size).unwrap_or_default()
                    };
                    self.entries.push(BrowserEntry {
                        path: node.path.clone(),
                        name: node.name.clone(),
                        selector,
                        folder: node.folder,
                        folder_empty: tree.folder_empty(node),
                        size_text,
                        modified_ms: node.modified_ms,
                    });
                }
            }
        }
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        true
    }
}

/// One flat recursive search match across loaded workspace folders (`v3.1.html` `C3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SearchHit {
    pub path: PathBuf,
    pub name: String,
    /// Preformatted debug selector (`ade-files-search-hit:<path>`).
    pub selector: String,
    pub folder: bool,
    /// True when `folder` is known to contain zero visible entries (`v1.2.3`).
    pub folder_empty: bool,
    /// Quiet parent folder location shown on the right (last 2 segments joined
    /// with ` › `, e.g. `app › agent_sidebar` or `puppyone-qubits`).
    pub location: String,
}

/// Revision- and query-keyed cache for recursive search matches so scrolling
/// search results never re-walks the workspace tree.
#[derive(Clone, Debug, Default)]
pub(super) struct SearchCache {
    key: Option<(u64, u64, String, String)>,
    pub hits: Vec<SearchHit>,
    #[cfg(test)]
    pub rebuilds: usize,
}

impl SearchCache {
    pub fn sync(&mut self, tree: &Tree, root_name: &str, query: &str) -> bool {
        let trimmed = query.trim();
        if let Some((tid, rev, cached_root, cached_query)) = &self.key
            && *tid == tree.id
            && *rev == tree.revision
            && cached_root == root_name
            && cached_query == trimmed
        {
            return false;
        }
        self.key = Some((
            tree.id,
            tree.revision,
            root_name.to_owned(),
            trimmed.to_owned(),
        ));
        self.hits = search_tree(tree, root_name, trimmed);
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        true
    }

    pub fn clear(&mut self) {
        self.key = None;
        self.hits.clear();
    }
}

/// Searches all loaded visible folders in `tree` for names matching `query`
/// (case-insensitive substring), returning up to [`MAX_SEARCH_HITS`] matches
/// with their short parent breadcrumb location.
pub(super) fn search_tree(tree: &Tree, root_name: &str, query: &str) -> Vec<SearchHit> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut parents = vec![root_name.to_owned()];
    fn walk(
        tree: &Tree,
        dir: &Path,
        parents: &mut Vec<String>,
        needle: &str,
        hits: &mut Vec<SearchHit>,
    ) {
        if hits.len() >= MAX_SEARCH_HITS {
            return;
        }
        let Some(children) = tree.visible_children(dir) else {
            return;
        };
        let location = {
            let start = parents.len().saturating_sub(2);
            parents[start..].join(" › ")
        };
        for node in children {
            if hits.len() >= MAX_SEARCH_HITS {
                return;
            }
            if node.name.to_lowercase().contains(needle) {
                let selector = format!("ade-files-search-hit:{}", node.path.to_string_lossy());
                hits.push(SearchHit {
                    path: node.path.clone(),
                    name: node.name.clone(),
                    selector,
                    folder: node.folder,
                    folder_empty: tree.folder_empty(node),
                    location: location.clone(),
                });
            }
            if node.folder && node.loaded {
                parents.push(node.name.clone());
                walk(tree, &node.path, parents, needle, hits);
                parents.pop();
            }
        }
    }
    walk(tree, Path::new(""), &mut parents, &needle, &mut hits);
    hits
}

/// Fixed-spacing Plan A (`ade-files-resize/v1.html`) column count:
/// `10px` horizontal padding each side, `82px` fixed tile width, `4px` column
/// gap (`86px` pitch). Extra width stays on the right instead of stretching tiles.
pub(super) fn grid_columns(pane_width: f32) -> usize {
    use super::reflow::{GRID_CELL_STEP, GRID_COL_GAP, GRID_PAD_X, GRID_TILE_WIDTH};
    if !pane_width.is_finite() || pane_width <= 0. {
        return 4;
    }
    let inner = (pane_width - 2. * GRID_PAD_X).max(GRID_TILE_WIDTH);
    ((inner + GRID_COL_GAP) / GRID_CELL_STEP).floor().max(1.) as usize
}

/// Compact Finder file size (`42 KB`, `1.4 MB`, `880 B`).
pub(super) fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * 1024.;
    const GB: f64 = 1024. * 1024. * 1024.;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        let kb = b / KB;
        if kb >= 10. {
            format!("{} KB", kb.round() as u64)
        } else {
            format!("{kb:.1} KB").replace(".0 ", " ")
        }
    } else if b < GB {
        let mb = b / MB;
        if mb >= 10. {
            format!("{} MB", mb.round() as u64)
        } else {
            format!("{mb:.1} MB").replace(".0 ", " ")
        }
    } else {
        let gb = b / GB;
        format!("{gb:.1} GB").replace(".0 ", " ")
    }
}

/// Compact Finder modification timestamp (`Today 10:42`, `Yesterday`, `Nov 3`, `2025-08-19`).
pub(super) fn format_modified_date(
    modified_ms: i64,
    now: DateTime<Local>,
    today_label: &str,
    yesterday_label: &str,
) -> String {
    let Some(dt) = Local.timestamp_millis_opt(modified_ms).single() else {
        return String::new();
    };
    let today = now.date_naive();
    let date = dt.date_naive();
    if date == today {
        format!("{today_label} {:02}:{:02}", dt.hour(), dt.minute())
    } else if today.pred_opt() == Some(date) {
        yesterday_label.to_owned()
    } else if dt.year() == now.year() {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let mon = MONTHS
            .get((dt.month().saturating_sub(1)) as usize)
            .copied()
            .unwrap_or("");
        format!("{mon} {}", dt.day())
    } else {
        format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Node;
    use core::prelude::v1::test;

    fn sample_tree() -> Tree {
        let mut tree = Tree::new();
        tree.roots = vec![
            Node {
                name: "dashboard".into(),
                folder: true,
                loaded: true,
                path: PathBuf::from("dashboard"),
                children: vec![
                    Node {
                        name: "data".into(),
                        folder: true,
                        loaded: true,
                        path: PathBuf::from("dashboard/data"),
                        children: vec![Node {
                            name: "mod.rs".into(),
                            folder: false,
                            path: PathBuf::from("dashboard/data/mod.rs"),
                            size: Some(1_024),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Node {
                        name: "dashboard.html".into(),
                        folder: false,
                        path: PathBuf::from("dashboard/dashboard.html"),
                        size: Some(43_008),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            Node {
                name: "README.md".into(),
                folder: false,
                path: PathBuf::from("README.md"),
                size: Some(2_048),
                ..Default::default()
            },
        ];
        tree.rebuild();
        tree
    }

    #[test]
    fn navigation_history_breadcrumbs_and_tree_switch_reset() {
        let tree = sample_tree();
        let mut nav = BrowserNav::default();
        nav.sync_tree(&tree);
        assert_eq!(nav.folder_title("workspace", false), "workspace");
        assert!(!nav.can_back());
        assert!(!nav.can_forward());

        assert!(nav.go(PathBuf::from("dashboard")));
        assert!(nav.go(PathBuf::from("dashboard/data")));
        assert_eq!(nav.folder_title("workspace", false), "data");
        assert_eq!(nav.folder_title("workspace", true), "workspace");
        assert_eq!(
            nav.breadcrumbs(),
            vec![
                ("dashboard".into(), PathBuf::from("dashboard")),
                ("data".into(), PathBuf::from("dashboard/data")),
            ]
        );
        assert!(nav.can_back());
        assert!(!nav.can_forward());

        assert_eq!(nav.go_back(), Some(PathBuf::from("dashboard")));
        assert!(nav.can_forward());
        assert_eq!(nav.go_forward(), Some(PathBuf::from("dashboard/data")));

        // Jumping to root via breadcrumb clears forward history.
        assert!(nav.go(PathBuf::new()));
        assert!(!nav.can_forward());
        assert!(nav.can_back());

        // Switching to a different computer/workspace resets all navigation.
        let other = Tree::new();
        assert!(nav.sync_tree(&other));
        assert!(nav.current.as_os_str().is_empty());
        assert!(!nav.can_back());
        assert!(!nav.can_forward());
    }

    #[test]
    fn long_breadcrumbs_collapse_leading_ancestors_into_ellipsis_menu() {
        let short = vec![
            ("src".into(), PathBuf::from("src")),
            ("app".into(), PathBuf::from("src/app")),
        ];
        let c_short = collapse_breadcrumbs("repo", &short, 3);
        assert!(c_short.hidden.is_empty());
        assert_eq!(c_short.visible.len(), 3);

        let deep = vec![
            ("puppy-one-rust".into(), PathBuf::from("puppy-one-rust")),
            ("src".into(), PathBuf::from("puppy-one-rust/src")),
            ("app".into(), PathBuf::from("puppy-one-rust/src/app")),
            (
                "agent_sidebar".into(),
                PathBuf::from("puppy-one-rust/src/app/agent_sidebar"),
            ),
        ];
        let c_deep = collapse_breadcrumbs("puppyone-qubits", &deep, 3);
        assert_eq!(
            c_deep.hidden,
            vec![
                ("puppyone-qubits".into(), PathBuf::new()),
                ("puppy-one-rust".into(), PathBuf::from("puppy-one-rust")),
                ("src".into(), PathBuf::from("puppy-one-rust/src")),
            ]
        );
        assert_eq!(
            c_deep.visible,
            vec![
                ("app".into(), PathBuf::from("puppy-one-rust/src/app")),
                (
                    "agent_sidebar".into(),
                    PathBuf::from("puppy-one-rust/src/app/agent_sidebar")
                ),
            ]
        );
    }

    #[test]
    fn recursive_search_returns_nested_matches_with_parent_location() {
        let tree = sample_tree();
        let hits = search_tree(&tree, "workspace", "mod");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "mod.rs");
        assert_eq!(hits[0].location, "dashboard › data");
        assert_eq!(hits[0].selector, "ade-files-search-hit:dashboard/data/mod.rs");

        let root_hits = search_tree(&tree, "workspace", "readme");
        assert_eq!(root_hits.len(), 1);
        assert_eq!(root_hits[0].name, "README.md");
        assert_eq!(root_hits[0].location, "workspace");
    }

    #[test]
    fn directory_and_search_caches_reuse_entries_until_revision_or_folder_changes() {
        let mut tree = sample_tree();
        let mut dir_cache = DirectoryCache::default();

        assert!(dir_cache.sync(&tree, Path::new("")));
        assert_eq!(dir_cache.rebuilds, 1);
        assert!(dir_cache.loaded);
        assert_eq!(dir_cache.entries.len(), 2);
        assert_eq!(dir_cache.entries[0].name, "dashboard");
        assert!(dir_cache.entries[0].folder);
        assert_eq!(dir_cache.entries[0].size_text, "");
        assert_eq!(dir_cache.entries[1].name, "README.md");
        assert_eq!(dir_cache.entries[1].size_text, "2 KB");

        // Repeated syncs at the same `(tree.id, tree.revision, folder)` are O(1) no-ops.
        assert!(!dir_cache.sync(&tree, Path::new("")));
        assert!(!dir_cache.sync(&tree, Path::new("")));
        assert_eq!(dir_cache.rebuilds, 1);

        // Navigating to a subfolder rebuilds once.
        assert!(dir_cache.sync(&tree, Path::new("dashboard")));
        assert_eq!(dir_cache.rebuilds, 2);
        assert_eq!(dir_cache.entries.len(), 2);
        assert_eq!(dir_cache.entries[0].name, "data");
        assert_eq!(dir_cache.entries[1].name, "dashboard.html");

        // Mutating the tree bumps `tree.revision` and invalidates the cache.
        tree.roots[0].children.retain(|n| n.name != "data");
        tree.rebuild();
        assert!(dir_cache.sync(&tree, Path::new("dashboard")));
        assert_eq!(dir_cache.rebuilds, 3);
        assert_eq!(dir_cache.entries.len(), 1);

        // Search cache behaves identically across repeated queries and revisions.
        let mut search_cache = SearchCache::default();
        assert!(search_cache.sync(&tree, "workspace", "dash"));
        assert_eq!(search_cache.rebuilds, 1);
        assert!(!search_cache.sync(&tree, "workspace", "  dash  "));
        assert_eq!(search_cache.rebuilds, 1);
        assert!(search_cache.sync(&tree, "workspace", "readme"));
        assert_eq!(search_cache.rebuilds, 2);
    }

    #[test]
    fn external_folder_deletion_climbs_to_nearest_existing_ancestor() {
        let mut tree = sample_tree();
        let mut nav = BrowserNav::default();
        nav.sync_tree(&tree);
        nav.go(PathBuf::from("dashboard/data"));

        // Remove `dashboard/data` externally.
        tree.roots[0].children.retain(|n| n.name != "data");
        tree.rebuild();
        assert!(nav.sync_tree(&tree));
        assert_eq!(nav.current, PathBuf::from("dashboard"));
    }

    #[test]
    fn responsive_grid_columns_and_byte_size_formatting() {
        assert_eq!(grid_columns(560.), 6);
        assert_eq!(grid_columns(420.), 4);
        assert_eq!(grid_columns(320.), 3);
        assert_eq!(grid_columns(120.), 1);

        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(1024), "1 KB");
        assert_eq!(format_byte_size(1536), "1.5 KB");
        assert_eq!(format_byte_size(43_008), "42 KB");
        assert_eq!(format_byte_size(1_468_006), "1.4 MB");
        assert_eq!(format_byte_size(25_165_824), "24 MB");
    }

    #[test]
    fn modified_date_formats_today_yesterday_same_year_and_older() {
        let now = Local.with_ymd_and_hms(2026, 12, 3, 16, 30, 0).unwrap();
        let today = Local
            .with_ymd_and_hms(2026, 12, 3, 10, 42, 0)
            .unwrap()
            .timestamp_millis();
        let yesterday = Local
            .with_ymd_and_hms(2026, 12, 2, 18, 0, 0)
            .unwrap()
            .timestamp_millis();
        let nov = Local
            .with_ymd_and_hms(2026, 11, 3, 9, 0, 0)
            .unwrap()
            .timestamp_millis();
        let last_year = Local
            .with_ymd_and_hms(2025, 8, 19, 9, 0, 0)
            .unwrap()
            .timestamp_millis();

        assert_eq!(
            format_modified_date(today, now, "Today", "Yesterday"),
            "Today 10:42"
        );
        assert_eq!(
            format_modified_date(yesterday, now, "Today", "Yesterday"),
            "Yesterday"
        );
        assert_eq!(
            format_modified_date(nov, now, "Today", "Yesterday"),
            "Nov 3"
        );
        assert_eq!(
            format_modified_date(last_year, now, "Today", "Yesterday"),
            "2025-08-19"
        );
    }

    #[test]
    fn folder_empty_reflects_unloaded_hint_and_loaded_children_transitions() {
        let mut tree = Tree::new();
        tree.roots = vec![
            Node {
                name: "empty-unloaded".into(),
                folder: true,
                loaded: false,
                empty: Some(true),
                path: PathBuf::from("empty-unloaded"),
                ..Default::default()
            },
            Node {
                name: "full-unloaded".into(),
                folder: true,
                loaded: false,
                empty: Some(false),
                path: PathBuf::from("full-unloaded"),
                ..Default::default()
            },
            Node {
                name: "empty-loaded".into(),
                folder: true,
                loaded: true,
                path: PathBuf::from("empty-loaded"),
                ..Default::default()
            },
            Node {
                name: "full-loaded".into(),
                folder: true,
                loaded: true,
                path: PathBuf::from("full-loaded"),
                children: vec![Node {
                    name: "a.md".into(),
                    folder: false,
                    path: PathBuf::from("full-loaded/a.md"),
                    size: Some(4),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        tree.rebuild();

        let mut dir_cache = DirectoryCache::default();
        dir_cache.sync(&tree, Path::new(""));
        let is_empty = |cache: &DirectoryCache, name: &str| {
            cache
                .entries
                .iter()
                .find(|e| e.name == name)
                .unwrap()
                .folder_empty
        };
        assert!(is_empty(&dir_cache, "empty-unloaded"));
        assert!(!is_empty(&dir_cache, "full-unloaded"));
        assert!(is_empty(&dir_cache, "empty-loaded"));
        assert!(!is_empty(&dir_cache, "full-loaded"));

        // Loaded children become empty -> folder_empty flips to true on next sync.
        tree.roots[3].children.clear();
        tree.rebuild();
        dir_cache.sync(&tree, Path::new(""));
        assert!(is_empty(&dir_cache, "full-loaded"));
    }
}
