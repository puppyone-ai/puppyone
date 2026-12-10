//! Back / Forward navigation history of one project's editor panes (the
//! browser's and Obsidian's history over documents).
//!
//! One history per project, not per pane: a pane shows one document from
//! the project's shared tabs and splits are made by dragging onto a pane's
//! edge, so most projects have one pane; a single chronological trail keeps
//! a closed split's past reachable. Each entry records the pane it was shown
//! in, so going back can return to that pane while it still exists.
//!
//! An entry is a document shown in the active pane and where it was left
//! (caret, scroll, table cell, page: the surface's [`SurfaceViewState`]).
//! Showing another document records it; consecutive visits of one document
//! are one entry; a visit after going back drops the entries ahead; at most
//! [`MAX_HISTORY_ENTRIES`] are kept. Going back or forward does not record
//! itself: the document it opens is expected ([`History::arrive`]) until it
//! shows or something else is opened. Paths are workspace-relative and
//! follow renames and moves; deleted documents are left out.
use super::view_state::SurfaceViewState;
use std::path::{Path, PathBuf};

/// How many documents a project's history keeps.
pub const MAX_HISTORY_ENTRIES: usize = 50;

/// Which way through the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
}

/// A document the active pane showed, and where it was left.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Workspace-relative path.
    pub path: PathBuf,
    /// The pane it was shown in.
    pub pane: String,
    /// Where it was left, once another document took its place.
    pub view: Option<SurfaceViewState>,
}

/// A project's navigation history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    entries: Vec<Entry>,
    /// The entry shown now (meaningless while `entries` is empty).
    current: usize,
    /// A Back / Forward still opening its document: the runtime's
    /// navigation count right after it asked.
    pending: Option<u64>,
}

impl History {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry shown now.
    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.current)
    }

    /// Whether there is an entry that way (deleted documents are only
    /// found out when going there).
    pub fn can_go(&self, direction: Direction) -> bool {
        match direction {
            Direction::Back => !self.entries.is_empty() && self.current > 0,
            Direction::Forward => self.current + 1 < self.entries.len(),
        }
    }

    /// `path` shows in `pane` now (`navigation`: the runtime's navigation
    /// count). `left` reads where a document was left, asked for the one
    /// shown until now. Returns whether an entry was added.
    pub fn observe(
        &mut self,
        path: &Path,
        pane: &str,
        navigation: u64,
        left: impl FnOnce(&Path) -> Option<SurfaceViewState>,
    ) -> bool {
        if let Some(asked) = self.pending {
            let arrived = self.current().is_some_and(|e| e.path == path);
            if !arrived && asked == navigation {
                // The document Back / Forward opens is still on its way.
                return false;
            }
            self.pending = None;
        }
        let view = self
            .current()
            .map(|e| e.path.clone())
            .and_then(|p| left(&p));
        self.visit(path.to_path_buf(), pane.to_owned(), view)
    }

    /// Record `path` shown in `pane`; `left` is where the document shown
    /// until now was left. The same document again only updates its pane.
    pub fn visit(&mut self, path: PathBuf, pane: String, left: Option<SurfaceViewState>) -> bool {
        if let Some(current) = self.entries.get_mut(self.current) {
            if current.path == path {
                current.pane = pane;
                return false;
            }
            if left.is_some() {
                current.view = left;
            }
            self.entries.truncate(self.current + 1);
        }
        self.entries.push(Entry {
            path,
            pane,
            view: None,
        });
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            let excess = self.entries.len() - MAX_HISTORY_ENTRIES;
            self.entries.drain(..excess);
        }
        self.current = self.entries.len() - 1;
        true
    }

    /// Step `direction` to the nearest document that still `exists`,
    /// dropping the deleted ones passed over; `left` is where the current
    /// document was left. The entry to open, if any.
    pub fn go(
        &mut self,
        direction: Direction,
        left: Option<SurfaceViewState>,
        exists: impl Fn(&Path) -> bool,
    ) -> Option<Entry> {
        if self.entries.is_empty() {
            return None;
        }
        let start = self.entries[self.current].clone();
        loop {
            let next = match direction {
                Direction::Back => self.current.checked_sub(1)?,
                Direction::Forward => Some(self.current + 1).filter(|i| *i < self.entries.len())?,
            };
            if exists(&self.entries[next].path) {
                if left.is_some() {
                    self.entries[self.current].view = left;
                }
                self.current = next;
                break;
            }
            self.entries.remove(next);
            if next < self.current {
                self.current -= 1;
            }
        }
        self.collapse();
        let target = self.entries[self.current].clone();
        // Dropping deleted entries can leave the start beside an entry of
        // its own document: nothing to open then.
        (target.path != start.path).then_some(target)
    }

    /// Back / Forward asked for its document (`navigation`: the runtime's
    /// navigation count after asking): until it shows, or something else
    /// is opened, what shows is not recorded.
    pub fn arrive(&mut self, navigation: u64) {
        self.pending = Some(navigation);
    }

    /// Files deleted or moved by a file operation: deleted documents (and
    /// everything in a deleted folder) leave the history, moved ones keep
    /// their entries at their new paths.
    pub fn reconcile(&mut self, removed: &[PathBuf], moved: &[(PathBuf, PathBuf)]) {
        for (from, to) in moved {
            self.rename(from, to);
        }
        for path in removed {
            self.remove(path);
        }
    }

    /// `from` (a document or a folder) is now `to`.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        for entry in &mut self.entries {
            if let Ok(rest) = entry.path.strip_prefix(from) {
                entry.path = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
            }
        }
        self.collapse();
    }

    /// `removed` (a document or a folder) is gone.
    pub fn remove(&mut self, removed: &Path) {
        let mut index = 0;
        while index < self.entries.len() {
            if self.entries[index].path.starts_with(removed) {
                self.entries.remove(index);
                if index < self.current || (index == self.current && self.current > 0) {
                    self.current -= 1;
                }
            } else {
                index += 1;
            }
        }
        if self.entries.is_empty() {
            self.current = 0;
            self.pending = None;
        }
        self.collapse();
    }

    /// Merge neighbouring entries of one document, keeping the current one.
    fn collapse(&mut self) {
        let mut index = 1;
        while index < self.entries.len() {
            if self.entries[index].path != self.entries[index - 1].path {
                index += 1;
                continue;
            }
            if index == self.current {
                self.entries.remove(index - 1);
                self.current -= 1;
            } else {
                self.entries.remove(index);
                if index < self.current {
                    self.current -= 1;
                }
            }
        }
        self.current = self.current.min(self.entries.len().saturating_sub(1));
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn at(scroll_y: f32) -> Option<SurfaceViewState> {
        Some(SurfaceViewState {
            selection: Some((scroll_y as usize, scroll_y as usize)),
            scroll_y,
            ..Default::default()
        })
    }

    fn paths(history: &History) -> Vec<&str> {
        history
            .entries()
            .iter()
            .map(|e| e.path.to_str().unwrap())
            .collect()
    }

    fn current(history: &History) -> &str {
        history.current().unwrap().path.to_str().unwrap()
    }

    fn visited(names: &[&str]) -> History {
        let mut history = History::default();
        for name in names {
            history.visit(PathBuf::from(name), "pane-1".into(), None);
        }
        history
    }

    const ALL: fn(&Path) -> bool = |_| true;

    #[test]
    fn visits_push_and_back_and_forward_walk_them() {
        let mut history = History::default();
        assert!(!history.can_go(Direction::Back));
        assert!(!history.can_go(Direction::Forward));
        assert!(history.visit("a.md".into(), "pane-1".into(), None));
        assert!(!history.can_go(Direction::Back));
        assert!(history.visit("b.md".into(), "pane-1".into(), at(120.)));
        assert!(history.can_go(Direction::Back));
        assert!(!history.can_go(Direction::Forward));
        assert_eq!(history.entries()[0].view, at(120.), "where a.md was left");

        let back = history.go(Direction::Back, at(40.), ALL).unwrap();
        assert_eq!(back.path, Path::new("a.md"));
        assert_eq!(back.view, at(120.));
        assert!(!history.can_go(Direction::Back));
        assert!(history.can_go(Direction::Forward));
        assert_eq!(history.go(Direction::Back, None, ALL), None);

        let forward = history.go(Direction::Forward, at(130.), ALL).unwrap();
        assert_eq!(forward.path, Path::new("b.md"));
        assert_eq!(forward.view, at(40.), "where b.md was left on going back");
        assert_eq!(history.entries()[0].view, at(130.));
        assert_eq!(history.go(Direction::Forward, None, ALL), None);
    }

    #[test]
    fn a_visit_after_going_back_drops_the_entries_ahead() {
        let mut history = visited(&["a.md", "b.md", "c.md"]);
        history.go(Direction::Back, None, ALL);
        history.go(Direction::Back, None, ALL);
        assert_eq!(current(&history), "a.md");
        history.visit("d.md".into(), "pane-1".into(), None);
        assert_eq!(paths(&history), ["a.md", "d.md"]);
        assert!(!history.can_go(Direction::Forward));
    }

    #[test]
    fn the_same_document_again_is_one_entry() {
        let mut history = visited(&["a.md", "a.md", "b.md", "b.md"]);
        assert_eq!(paths(&history), ["a.md", "b.md"]);
        assert!(!history.visit("b.md".into(), "pane-2".into(), at(9.)));
        assert_eq!(history.current().unwrap().pane, "pane-2");
        // A document again later is a new entry.
        history.visit("a.md".into(), "pane-1".into(), None);
        assert_eq!(paths(&history), ["a.md", "b.md", "a.md"]);
    }

    #[test]
    fn at_most_fifty_entries_are_kept() {
        let names: Vec<String> = (0..60).map(|i| format!("{i}.md")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut history = visited(&names);
        assert_eq!(history.entries().len(), MAX_HISTORY_ENTRIES);
        assert_eq!(paths(&history)[0], "10.md");
        assert_eq!(current(&history), "59.md");
        let mut steps = 0;
        while history.go(Direction::Back, None, ALL).is_some() {
            steps += 1;
        }
        assert_eq!(steps, MAX_HISTORY_ENTRIES - 1);
        assert_eq!(current(&history), "10.md");
    }

    #[test]
    fn going_back_skips_and_drops_deleted_documents() {
        let mut history = visited(&["a.md", "gone.md", "b.md"]);
        let exists = |p: &Path| p != Path::new("gone.md");
        let back = history.go(Direction::Back, None, exists).unwrap();
        assert_eq!(back.path, Path::new("a.md"));
        assert_eq!(paths(&history), ["a.md", "b.md"]);
        let forward = history.go(Direction::Forward, None, exists).unwrap();
        assert_eq!(forward.path, Path::new("b.md"));

        // Nothing left that way: the deleted entries go, nothing opens.
        let mut history = visited(&["gone.md", "b.md"]);
        assert_eq!(history.go(Direction::Back, None, exists), None);
        assert_eq!(paths(&history), ["b.md"]);
        assert!(!history.can_go(Direction::Back));

        // Dropping a deleted document between two visits of another one
        // leaves one entry of it: nothing to open.
        let mut history = visited(&["a.md", "gone.md", "a.md"]);
        assert_eq!(history.go(Direction::Back, None, exists), None);
        assert_eq!(paths(&history), ["a.md"]);
    }

    #[test]
    fn a_deleting_file_operation_removes_documents_and_folders() {
        let mut history = visited(&["a.md", "notes/x.md", "b.md", "notes/y.md", "c.md"]);
        history.reconcile(&[PathBuf::from("notes")], &[]);
        assert_eq!(paths(&history), ["a.md", "b.md", "c.md"]);
        assert_eq!(current(&history), "c.md");

        // The current document deleted: the one before it is current.
        let mut history = visited(&["a.md", "b.md", "c.md"]);
        history.go(Direction::Back, None, ALL);
        history.remove(Path::new("b.md"));
        assert_eq!(current(&history), "a.md");
        assert!(history.can_go(Direction::Forward));

        // Removing a document between two visits of another merges them.
        let mut history = visited(&["a.md", "b.md", "a.md", "c.md"]);
        history.remove(Path::new("b.md"));
        assert_eq!(paths(&history), ["a.md", "c.md"]);
        assert_eq!(current(&history), "c.md");

        let mut history = visited(&["a.md"]);
        history.remove(Path::new("a.md"));
        assert!(history.entries().is_empty());
        assert!(!history.can_go(Direction::Back));
        assert!(!history.can_go(Direction::Forward));
    }

    #[test]
    fn renamed_and_moved_documents_keep_their_entries() {
        let mut history = History::default();
        history.visit("a.md".into(), "pane-1".into(), None);
        history.visit("notes/x.md".into(), "pane-1".into(), at(7.));
        history.visit("b.md".into(), "pane-1".into(), at(8.));
        history.reconcile(
            &[],
            &[
                (PathBuf::from("a.md"), PathBuf::from("renamed.md")),
                (PathBuf::from("notes"), PathBuf::from("archive/notes")),
            ],
        );
        assert_eq!(
            paths(&history),
            ["renamed.md", "archive/notes/x.md", "b.md"]
        );
        let back = history.go(Direction::Back, None, ALL).unwrap();
        assert_eq!(back.path, Path::new("archive/notes/x.md"));
        assert_eq!(back.view, at(8.));
        // A rename onto its neighbour's name leaves one entry.
        history.rename(Path::new("archive/notes/x.md"), Path::new("renamed.md"));
        assert_eq!(paths(&history), ["renamed.md", "b.md"]);
        assert_eq!(current(&history), "renamed.md");
    }

    #[test]
    fn going_back_does_not_record_itself_while_its_document_opens() {
        let mut history = visited(&["a.md", "b.md"]);
        let back = history.go(Direction::Back, None, ALL).unwrap();
        history.arrive(7);
        // b.md still shows while a.md is read: nothing is recorded.
        assert!(!history.observe(Path::new("b.md"), "pane-1", 7, |_| None));
        assert_eq!(paths(&history), ["a.md", "b.md"]);
        // a.md arrives.
        assert!(!history.observe(&back.path, "pane-1", 7, |_| None));
        assert!(history.can_go(Direction::Forward));
        // A later visit records as usual.
        assert!(history.observe(Path::new("c.md"), "pane-1", 8, |_| at(3.)));
        assert_eq!(paths(&history), ["a.md", "c.md"]);
        assert_eq!(history.entries()[0].view, at(3.));

        // Something else opened before the document arrived: it is recorded.
        let mut history = visited(&["a.md", "b.md"]);
        history.go(Direction::Back, None, ALL);
        history.arrive(3);
        assert!(history.observe(Path::new("d.md"), "pane-1", 4, |_| None));
        assert_eq!(paths(&history), ["a.md", "d.md"]);
    }
}
