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
