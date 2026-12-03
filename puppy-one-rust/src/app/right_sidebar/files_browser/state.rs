//! Pure navigation state machine and Finder display formatters for the ADE
//! View right-sidebar `Files` browser (`ade-computer-identity` v2.1).
//!
//! Kept completely free of GPUI/window dependencies so history traversal,
//! external-deletion fallback, responsive grid column math, and human date/size
//! formatting can be exhaustively unit-tested.
use crate::model::{Node, Tree};
use chrono::{DateTime, Datelike as _, Local, TimeZone as _, Timelike as _};
use std::path::{Path, PathBuf};

const MAX_HISTORY: usize = 64;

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

/// Filters `items` by a case-insensitive substring query (empty query returns
/// all items in their Finder order).
pub(super) fn filter_items<'a>(items: Vec<&'a Node>, query: &str) -> Vec<&'a Node> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return items;
    }
    items
        .into_iter()
        .filter(|n| n.name.to_lowercase().contains(&needle))
        .collect()
}

/// Responsive `repeat(auto-fill, minmax(100px, 1fr))` column count matching
/// `v2.1.html`'s `.grid` (`14px` horizontal padding each side, `4px` column gap).
pub(super) fn grid_columns(pane_width: f32) -> usize {
    if !pane_width.is_finite() || pane_width <= 0. {
        return 4;
    }
    let inner = (pane_width - 28.).max(100.);
    ((inner + 4.) / 104.).floor().max(1.) as usize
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
        return "—".into();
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
        assert_eq!(grid_columns(560.), 5);
        assert_eq!(grid_columns(420.), 3);
        assert_eq!(grid_columns(320.), 2);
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
}
