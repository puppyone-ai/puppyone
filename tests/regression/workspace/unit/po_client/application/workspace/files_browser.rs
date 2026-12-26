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
    assert_eq!(
        hits[0].selector,
        "ade-files-search-hit:dashboard/data/mod.rs"
    );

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
fn byte_size_formatting() {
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
