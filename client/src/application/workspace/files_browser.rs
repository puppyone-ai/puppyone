//! Pure navigation state machine, recursive tree search, long-path breadcrumb
//! collapsing, and Finder display formatters for the `Files` browser, shared
//! by desktop and mobile.
//!
//! Kept completely free of UI/window dependencies so history traversal,
//! external-deletion fallback, long-path collapsing, search hits, and human
//! date/size formatting can be exhaustively unit-tested.
use crate::model::Tree;
use chrono::{DateTime, Datelike as _, Local, TimeZone as _, Timelike as _};
use std::path::{Path, PathBuf};

const MAX_HISTORY: usize = 64;
const MAX_SEARCH_HITS: usize = 80;

/// Per-drawer Finder folder navigation state (resets automatically whenever the
/// active workspace / computer changes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserNav {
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
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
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
        path_breadcrumbs(&self.current)
    }
}

/// Normalizes a workspace-relative path into forward-slash form for stable
/// cross-OS debug selectors (`ade-files-item:`, `ade-files-crumb:`, etc.).
pub fn selector_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Breaks a workspace-relative path (folder or file) into cumulative
/// `(segment_label, relative_path)` crumbs beneath the workspace root.
pub fn path_breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for comp in path.components() {
        if let std::path::Component::Normal(part) = comp {
            acc.push(part);
            out.push((part.to_string_lossy().into_owned(), acc.clone()));
        }
    }
    out
}

/// Result of collapsing a deep breadcrumb trail (`v3.1.html` "路径太长").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollapsedBreadcrumbs {
    /// Leading ancestor segments collapsed into the clickable `…` menu
    /// (empty when the full trail fits).
    pub hidden: Vec<(String, PathBuf)>,
    /// Always-visible trailing segments (at least `[parent, current]` when
    /// collapsed, or the full `[root, ...]` trail when short).
    pub visible: Vec<(String, PathBuf)>,
}

/// Collapses `[root_name, ...crumbs]` into `… › parent › current` whenever the
/// full trail exceeds `max_visible` segments (matching `v3.1.html` `C2`).
pub fn collapse_breadcrumbs(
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
pub struct BrowserEntry {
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
pub struct DirectoryCache {
    key: Option<(u64, u64, PathBuf)>,
    pub loaded: bool,
    pub error: Option<String>,
    pub entries: Vec<BrowserEntry>,
    #[cfg(any(test, feature = "test-support"))]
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
                    let selector = format!("ade-files-item:{}", selector_path(&node.path));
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
        #[cfg(any(test, feature = "test-support"))]
        {
            self.rebuilds += 1;
        }
        true
    }
}

/// One flat recursive search match across loaded workspace folders (`v3.1.html` `C3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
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
pub struct SearchCache {
    key: Option<(u64, u64, String, String)>,
    pub hits: Vec<SearchHit>,
    #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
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
pub fn search_tree(tree: &Tree, root_name: &str, query: &str) -> Vec<SearchHit> {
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
                let selector = format!("ade-files-search-hit:{}", selector_path(&node.path));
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

/// Compact Finder file size (`42 KB`, `1.4 MB`, `880 B`).
pub fn format_byte_size(bytes: u64) -> String {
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
pub fn format_modified_date(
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

/// Formats `modified_ms` relative to the current local wall clock.
pub fn format_modified_date_now(
    modified_ms: i64,
    today_label: &str,
    yesterday_label: &str,
) -> String {
    format_modified_date(modified_ms, Local::now(), today_label, yesterday_label)
}

#[cfg(test)]
#[path = "../../../../tests/regression/workspace/unit/po_client/application/workspace/files_browser.rs"]
mod unit_tests;
