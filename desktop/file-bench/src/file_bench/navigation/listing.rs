//! The workspace's file listing (the product's `listReferenceTargets`): every
//! file of a Workspace Folder, read folder by folder through the workspace's
//! own provider (so a Cloud or remote workspace lists the same way the
//! Explorer does), skipping heavy and ignored folders, bounded at
//! [`MAX_LISTED_ENTRIES`]. Links resolve against it, so a document in a
//! folder the Explorer never opened is found rather than "missing".
//!
//! Reading is the host's job, off the UI thread; this module is the pure
//! walk and the index it yields. Later consumers (backlinks, `[[`
//! completion) read [`WorkspaceFiles::documents`] and each file's
//! [`FileStamp`].
use super::{Document, ReferenceIndex};
use crate::model::Node;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The most entries (files and folders) one listing reads; beyond it the
/// listing is [`WorkspaceFiles::truncated`] and unknown targets stay
/// [`super::Status::Unresolved`].
pub const MAX_LISTED_ENTRIES: usize = 50_000;

/// Folders never listed, whatever the Explorer's exclude patterns say:
/// version-control metadata, the app's own state, and dependency or build
/// output trees.
pub const SKIPPED_FOLDERS: [&str; 6] =
    [".git", ".hg", ".svn", ".puppyone", "node_modules", "target"];

/// What the provider said about a listed file when it was listed: what a
/// later listing compares to tell a changed file from an unchanged one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileStamp {
    pub size: Option<u64>,
    pub modified_ms: Option<i64>,
}

impl FileStamp {
    /// Whether the provider reported enough to compare: without a
    /// modification time an unchanged stamp proves nothing.
    pub fn known(&self) -> bool {
        self.modified_ms.is_some()
    }
}

/// A workspace's files, and the reference index built from them.
#[derive(Debug)]
pub struct WorkspaceFiles {
    documents: Vec<Document>,
    paths: HashSet<String>,
    stamps: HashMap<String, FileStamp>,
    truncated: bool,
    index: Arc<ReferenceIndex>,
}

impl WorkspaceFiles {
    /// Walk the workspace breadth first from its root. `list` reads one
    /// folder (`Workspace::list`); `excluded` is the Explorer's visibility
    /// (`Visibility::excluded`); `cancelled` stops a superseded walk early.
    /// `None` when the root cannot be read or the walk was cancelled. A
    /// folder that cannot be read leaves the listing truncated.
    pub fn crawl<E>(
        mut list: impl FnMut(&Path) -> Result<Vec<Node>, E>,
        excluded: impl Fn(&Path) -> bool,
        cancelled: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut documents = Vec::new();
        let mut stamps = HashMap::new();
        let mut truncated = false;
        let mut seen = 0usize;
        let mut queue: VecDeque<PathBuf> = VecDeque::from([PathBuf::new()]);
        while let Some(folder) = queue.pop_front() {
            if cancelled() {
                return None;
            }
            let entries = match list(&folder) {
                Ok(entries) => entries,
                Err(_) if folder.as_os_str().is_empty() => return None,
                Err(_) => {
                    truncated = true;
                    continue;
                }
            };
            for node in entries {
                if excluded(&node.path) || node.folder && skipped(&node.name) {
                    continue;
                }
                seen += 1;
                if seen > MAX_LISTED_ENTRIES {
                    truncated = true;
                    queue.clear();
                    break;
                }
                if node.folder {
                    queue.push_back(node.path);
                } else {
                    let path = node.path.to_string_lossy().replace('\\', "/");
                    stamps.insert(
                        path.clone(),
                        FileStamp {
                            size: node.size,
                            modified_ms: node.modified_ms,
                        },
                    );
                    documents.push(Document {
                        path,
                        name: node.name,
                    });
                }
            }
        }
        let mut files = Self::new(documents, truncated);
        files.stamps = stamps;
        Some(files)
    }

    /// A listing of `documents`; `truncated` when it may be missing some.
    pub fn new(documents: Vec<Document>, truncated: bool) -> Self {
        let paths = documents.iter().map(|d| d.path.clone()).collect();
        let index = Arc::new(if truncated {
            ReferenceIndex::new(documents.clone())
        } else {
            ReferenceIndex::complete(documents.clone())
        });
        Self {
            documents,
            paths,
            stamps: HashMap::new(),
            truncated,
            index,
        }
    }

    /// This listing with the stamps the provider reported for its files.
    pub fn with_stamps(mut self, stamps: HashMap<String, FileStamp>) -> Self {
        self.stamps = stamps;
        self
    }

    /// What the provider reported for `path` when it was listed (unknown
    /// when it reported nothing, or `path` was not listed).
    pub fn stamp(&self, path: &str) -> FileStamp {
        self.stamps.get(path).copied().unwrap_or_default()
    }

    /// Every listed file (workspace-relative, `/`-separated), in walk order.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// Whether `path` (workspace-relative, `/`-separated) was listed.
    pub fn contains(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    /// The walk stopped at the entry cap or skipped an unreadable folder.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// The index over the listing alone.
    pub fn index(&self) -> &Arc<ReferenceIndex> {
        &self.index
    }

    /// The index links resolve against: the listing, plus the files the
    /// Explorer shows that the listing has not seen yet (created since it
    /// was read). Without such files it is the listing's own index, so the
    /// context stays the same while folders open and close.
    pub fn reference_index(&self, hydrated: &[Document]) -> Arc<ReferenceIndex> {
        let extra: Vec<Document> = hydrated
            .iter()
            .filter(|d| !self.contains(&d.path))
            .cloned()
            .collect();
        if extra.is_empty() {
            self.index.clone()
        } else {
            Arc::new(self.index.extended(extra))
        }
    }
}

fn skipped(name: &str) -> bool {
    SKIPPED_FOLDERS
        .iter()
        .any(|skipped| skipped.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::file_bench::navigation::Resolution;
    use std::{cell::Cell, collections::HashMap};

    fn node(path: &str, folder: bool) -> Node {
        Node {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            folder,
            ..Default::default()
        }
    }

    /// A fake provider: folder → its entries.
    fn provider(entries: &[(&str, bool)]) -> HashMap<PathBuf, Vec<Node>> {
        let mut folders: HashMap<PathBuf, Vec<Node>> = HashMap::new();
        folders.insert(PathBuf::new(), Vec::new());
        for &(path, folder) in entries {
            let parent = Path::new(path).parent().unwrap_or(Path::new("")).to_owned();
            folders.entry(parent).or_default().push(node(path, folder));
            if folder {
                folders.entry(path.into()).or_default();
            }
        }
        folders
    }

    #[test]
    fn the_walk_lists_unopened_folders_and_skips_heavy_and_excluded_ones() {
        let folders = provider(&[
            ("notes", true),
            ("notes/deep", true),
            ("notes/deep/Roadmap.md", false),
            ("data.csv", false),
            (".git", true),
            (".git/HEAD", false),
            ("node_modules", true),
            ("node_modules/pkg.md", false),
            ("Target", true),
            ("Target/build.md", false),
            ("private", true),
            ("private/secret.md", false),
            (".DS_Store", false),
        ]);
        let reads = Cell::new(0);
        let files = WorkspaceFiles::crawl(
            |folder: &Path| {
                reads.set(reads.get() + 1);
                folders.get(folder).cloned().ok_or(())
            },
            |path| path == Path::new("private") || path.ends_with(".DS_Store"),
            || false,
        )
        .unwrap();
        let mut paths: Vec<_> = files.documents().iter().map(|d| d.path.as_str()).collect();
        paths.sort();
        assert_eq!(paths, ["data.csv", "notes/deep/Roadmap.md"]);
        assert!(!files.truncated());
        // Skipped folders are never read.
        assert_eq!(reads.get(), 3);
        // A complete listing knows what is missing.
        assert!(files.index().is_complete());
        let found = files.index().resolve("data.csv", "Roadmap");
        assert_eq!(found.path.as_deref(), Some("notes/deep/Roadmap.md"));
        assert_eq!(
            files.index().resolve("data.csv", "Nowhere"),
            Resolution::default()
        );
    }

    #[test]
    fn a_cut_short_walk_keeps_unknown_targets_openable() {
        let folders = provider(&[
            ("a", true),
            ("a/x.md", false),
            ("b", true),
            ("b/y.md", false),
        ]);
        let files = WorkspaceFiles::crawl(
            |folder: &Path| {
                if folder == Path::new("b") {
                    Err(())
                } else {
                    folders.get(folder).cloned().ok_or(())
                }
            },
            |_| false,
            || false,
        )
        .unwrap();
        assert!(files.truncated());
        assert!(!files.index().is_complete());
        assert_eq!(
            files.index().resolve("a/x.md", "y").candidates,
            ["a/y", "a/y.md", "a/y.markdown", "y", "y.md", "y.markdown"]
        );
        // An unreadable root, or a superseded walk, yields nothing.
        assert!(WorkspaceFiles::crawl(|_| Err::<Vec<Node>, _>(()), |_| false, || false).is_none());
        assert!(
            WorkspaceFiles::crawl(
                |f: &Path| folders.get(f).cloned().ok_or(()),
                |_| false,
                || true
            )
            .is_none()
        );
    }

    #[test]
    fn the_walk_stops_at_its_entry_cap() {
        let many: Vec<Node> = (0..MAX_LISTED_ENTRIES + 10)
            .map(|i| node(&format!("f{i}.md"), false))
            .collect();
        let files =
            WorkspaceFiles::crawl(|_| Ok::<_, ()>(many.clone()), |_| false, || false).unwrap();
        assert!(files.truncated());
        assert_eq!(files.documents().len(), MAX_LISTED_ENTRIES);
    }

    /// The listing keeps what the provider said about each file, so the
    /// next one can tell which changed.
    #[test]
    fn the_walk_keeps_each_files_stamp() {
        let mut entry = node("notes/a.md", false);
        entry.size = Some(12);
        entry.modified_ms = Some(1_700);
        let files = WorkspaceFiles::crawl(
            |folder: &Path| {
                Ok::<_, ()>(if folder.as_os_str().is_empty() {
                    vec![node("notes", true), node("b.md", false)]
                } else {
                    vec![entry.clone()]
                })
            },
            |_| false,
            || false,
        )
        .unwrap();
        assert_eq!(
            files.stamp("notes/a.md"),
            FileStamp {
                size: Some(12),
                modified_ms: Some(1_700)
            }
        );
        assert!(files.stamp("notes/a.md").known());
        assert!(!files.stamp("b.md").known());
        assert_eq!(files.stamp("elsewhere.md"), FileStamp::default());
    }

    #[test]
    fn files_the_explorer_shows_before_the_listing_sees_them_still_resolve() {
        let files = WorkspaceFiles::new(
            vec![Document {
                path: "notes/a.md".into(),
                name: "a.md".into(),
            }],
            false,
        );
        let same = files.reference_index(&[Document {
            path: "notes/a.md".into(),
            name: "a.md".into(),
        }]);
        assert!(Arc::ptr_eq(&same, files.index()));
        let created = files.reference_index(&[Document {
            path: "notes/new.md".into(),
            name: "new.md".into(),
        }]);
        assert!(created.is_complete());
        assert_eq!(
            created.resolve("notes/a.md", "new").path.as_deref(),
            Some("notes/new.md")
        );
        assert_eq!(
            created.resolve("notes/a.md", "a").path.as_deref(),
            Some("notes/a.md")
        );
    }
}
