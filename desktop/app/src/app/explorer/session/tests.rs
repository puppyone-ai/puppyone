use super::*;
use core::prelude::v1::test;
use gpui::{TestAppContext, point, px};
#[gpui::test]
fn project_return_restores_explorer_state_and_revalidates_loaded_folders(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    std::fs::create_dir(first.path().join("folder")).unwrap();
    std::fs::write(first.path().join("folder/a.md"), "a").unwrap();
    let a = Workspace::open(first.path()).unwrap();
    let b = Workspace::open(second.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let identity = explorer.update(cx, |e, cx| {
        e.load_workspace(a.clone(), a.list(Path::new("")).unwrap(), cx);
        e.tree
            .attach_children(Path::new("folder"), a.list(Path::new("folder")).unwrap());
        e.tree.select(Path::new("folder/a.md"), false, false);
        e.clipboard = Some(FileClipboard::Copy(vec!["folder/a.md".into()]));
        e.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-64.)));
        let id = e.tree.id;
        e.load_workspace(b.clone(), b.list(Path::new("")).unwrap(), cx);
        assert_ne!(e.tree.id, id);
        assert!(e.clipboard.is_none());
        id
    });
    std::fs::write(first.path().join("folder/new.md"), "new").unwrap();
    explorer.update(cx, |e, cx| {
        e.load_workspace(a.clone(), a.list(Path::new("")).unwrap(), cx)
    });
    cx.run_until_parked();
    explorer.update(cx, |e, _| {
        assert_eq!(e.tree.id, identity);
        assert!(e.tree.find_mut(Path::new("folder")).unwrap().expanded);
        assert_eq!(e.tree.selected, Path::new("folder/a.md"));
        assert!(e.tree.selection.contains(Path::new("folder/a.md")));
        assert!(matches!(&e.clipboard, Some(FileClipboard::Copy(paths)) if paths == &[PathBuf::from("folder/a.md")]));
        assert_eq!(e.scroll.0.borrow().base_handle.offset().y, px(-64.));
        assert!(e.tree.index_of(Path::new("folder/new.md")).is_some());
    });
}
#[gpui::test]
fn failed_import_or_move_shows_above_the_tree_and_retry_rereads_the_root(cx: &mut TestAppContext) {
    use crate::file_bench::workbench::resource_operations::Outcome;
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "a").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let owner = explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        crate::file_bench::workbench::catalog::resource_key(&ws.resource_id(Path::new("")).unwrap())
    });
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            seen.borrow_mut().push(format!("{event:?}"))
        })
        .detach()
    });
    // An import (DataWorkspace.importFiles) fails: the error sits above the
    // tree instead of opening the shell's error dialog.
    explorer.update(cx, |e, cx| {
        e.run_op(FileOp::Import(vec!["/tmp/x".into()], PathBuf::new()), cx);
        let outcome = Outcome {
            error: Some("disk full".into()),
            ..Default::default()
        };
        e.finish_op(&owner, outcome, cx);
        assert_eq!(e.operation_error.as_deref(), Some("disk full"));
        assert!(!e.op);
    });
    assert!(!events.borrow().iter().any(|e| e.starts_with("Error")));
    // A new move clears the previous operation error when it starts.
    explorer.update(cx, |e, cx| {
        e.run_op(FileOp::Move(vec!["a.md".into()], "x".into()), cx);
        assert_eq!(e.operation_error, None);
        e.finish_op(&owner, Outcome::default(), cx);
    });
    // Other operations still report through the dialog.
    explorer.update(cx, |e, cx| {
        e.run_op(FileOp::Delete(vec!["a.md".into()]), cx);
        let outcome = Outcome {
            error: Some("denied".into()),
            ..Default::default()
        };
        e.finish_op(&owner, outcome, cx);
        assert_eq!(e.operation_error, None);
    });
    assert!(events.borrow().iter().any(|e| e.starts_with("Error")));
    // Retry (onRetryFolder(null)) dismisses the banner and rereads the root.
    explorer.update(cx, |e, cx| {
        e.operation_error = Some("disk full".into());
        e.retry_root(cx);
        assert_eq!(e.operation_error, None);
    });
    assert!(events.borrow().iter().any(|e| e == "LoadChildren(\"\")"));
    std::fs::write(dir.path().join("b.md"), "b").unwrap();
    explorer.update(cx, |e, cx| {
        e.children_loaded(Path::new(""), ws.list(Path::new("")), cx);
        assert!(e.tree.index_of(Path::new("b.md")).is_some());
        // A failed root reread becomes the banner, not a row.
        e.children_loaded(
            Path::new(""),
            Err(crate::workspace::contracts::Error::new(
                crate::workspace::contracts::ErrorKind::Io,
                "offline",
            )),
            cx,
        );
        assert!(e.operation_error.is_some());
    });
}
/// A subscription the workspace refuses is reported, with its Retry, rather
/// than leaving the tree silently unwatched.
#[cfg(unix)]
#[gpui::test]
fn a_refused_directory_subscription_is_reported(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("gone");
    std::fs::create_dir(&root).unwrap();
    let ws = Workspace::open(&root).unwrap();
    std::fs::remove_dir(&root).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            seen.borrow_mut().push(format!("{event:?}"))
        })
        .detach()
    });
    explorer.update(cx, |e, cx| e.load_workspace(ws.clone(), Vec::new(), cx));
    cx.run_until_parked();
    explorer.read_with(cx, |e, _| assert!(e.watch.is_none()));
    assert!(
        events.borrow().iter().any(|e| e.starts_with("WatchFailed")),
        "{:?}",
        events.borrow()
    );
}
#[gpui::test]
fn external_changes_reread_loaded_folders_through_the_directory_subscription(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "a").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx)
    });
    explorer.read_with(cx, |e, _| assert!(e.watch.is_some()));
    // Give FSEvents a moment to arm before the external write.
    std::thread::sleep(std::time::Duration::from_millis(300));
    std::fs::write(dir.path().join("from-agent.md"), "x").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        if explorer.read_with(cx, |e, _| {
            e.tree.index_of(Path::new("from-agent.md")).is_some()
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the tree never saw the external file"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
#[gpui::test]
fn copied_items_of_a_local_folder_also_go_to_the_system_file_clipboard(cx: &mut TestAppContext) {
    use crate::platform::file_pasteboard::take_written;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    std::fs::write(dir.path().join("a.md"), "a").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences.clone(), cx));
    take_written();
    explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        let paths = vec![PathBuf::from("a.md"), PathBuf::from("folder")];
        e.copy(paths.clone(), cx);
        // Paste here still copies them.
        assert_eq!(e.clipboard, Some(FileClipboard::Copy(paths)));
    });
    let root = ws.local_root().unwrap();
    assert_eq!(
        take_written(),
        Some(vec![root.join("a.md"), root.join("folder")])
    );

    // Cut stays in the Explorer: Finder has no cut files to paste.
    explorer.update(cx, |e, cx| {
        e.set_clipboard(FileClipboard::Cut(vec!["a.md".into()]), cx)
    });
    assert_eq!(take_written(), None);
    // Nothing selected, or no folder on this computer: the system clipboard
    // keeps what it had.
    explorer.update(cx, |e, cx| e.copy(vec![], cx));
    assert_eq!(take_written(), None);
    let fixture = cx.new(|cx| ExplorerSession::new(true, preferences, cx));
    fixture.update(cx, |e, cx| e.copy(vec!["a.md".into()], cx));
    assert_eq!(take_written(), None);
}
#[gpui::test]
fn the_file_clipboard_says_what_it_holds_does_and_did(cx: &mut TestAppContext) {
    use crate::file_bench::workbench::resource_operations::Outcome;
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("a.md"), "a").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let owner = explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        crate::file_bench::workbench::catalog::resource_key(&ws.resource_id(Path::new("")).unwrap())
    });
    explorer.update(cx, |e, cx| {
        e.set_clipboard(FileClipboard::Cut(vec!["a.md".into()]), cx);
        assert_eq!(
            e.notice(),
            Some(&Notice::Selected {
                cut: true,
                count: 1
            })
        );
        e.paste_into("docs".into(), cx);
        assert_eq!(
            e.notice(),
            Some(&Notice::Working {
                mode: Mode::Move,
                count: 1
            })
        );
        e.finish_op(&owner, Outcome::default(), cx);
        assert_eq!(
            e.notice(),
            Some(&Notice::Done {
                mode: Mode::Move,
                count: 1,
                target: Some("docs".into())
            })
        );
        // A duplicate that fails says why in its notice.
        e.duplicate(vec!["docs".into()], cx);
        let outcome = Outcome {
            error: Some("denied".into()),
            ..Default::default()
        };
        e.finish_op(&owner, outcome, cx);
        assert_eq!(
            e.notice(),
            Some(&Notice::Failed {
                detail: "denied".into()
            })
        );
        e.dismiss_notice(cx);
        assert_eq!(e.notice(), None);
    });
}

#[path = "tests/scoped_refresh.rs"]
mod scoped_refresh;

#[gpui::test]
fn a_finished_import_emits_one_typed_event_with_its_counts(cx: &mut TestAppContext) {
    use crate::file_bench::workbench::resource_operations::Outcome;
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "a").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let owner = explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        crate::file_bench::workbench::catalog::resource_key(&ws.resource_id(Path::new("")).unwrap())
    });
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    explorer.update(cx, |e, cx| {
        e.run_op(FileOp::Import(vec!["/tmp/x".into()], PathBuf::new()), cx);
        let outcome = Outcome {
            import: Some((2, 1)),
            error: Some("too large".into()),
            ..Default::default()
        };
        e.finish_op(&owner, outcome, cx);
    });
    // A local workspace is told apart, and no other operation emits it.
    explorer.update(cx, |e, cx| {
        e.run_op(FileOp::Delete(vec!["a.md".into()]), cx);
        e.finish_op(&owner, Outcome::default(), cx);
    });
    let imported: Vec<_> = events
        .borrow()
        .iter()
        .filter(|e| matches!(e, SessionEvent::FilesImported { .. }))
        .cloned()
        .collect();
    assert_eq!(
        imported,
        vec![SessionEvent::FilesImported {
            imported: 2,
            failed: 1,
            cloud: false
        }]
    );
}
/// `loadLinkedPathNode`: a document opened in folders the tree never read
/// reads them one after another, then shows and selects it.
#[gpui::test]
fn revealing_a_document_reads_the_folders_it_sits_in(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
    std::fs::write(dir.path().join("a/b/c.md"), "c").unwrap();
    std::fs::write(dir.path().join("top.md"), "t").unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let loads = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = loads.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            if let SessionEvent::LoadChildren(path) = event {
                seen.borrow_mut().push(path.clone())
            }
        })
        .detach()
    });
    explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        e.select(Path::new("top.md"), false, false, cx);
        e.reveal(Path::new("a/b/c.md"), cx);
    });
    // The shell answers each request with the folder's listing.
    for _ in 0..2 {
        let folder = loads.borrow_mut().pop().expect("a folder to read");
        explorer.update(cx, |e, cx| e.children_loaded(&folder, ws.list(&folder), cx));
    }
    explorer.read_with(cx, |e, _| {
        assert!(loads.borrow().is_empty());
        assert!(e.tree.index_of(Path::new("a/b/c.md")).is_some());
        assert_eq!(e.tree.selected_roots(), vec![PathBuf::from("a/b/c.md")]);
        assert!(e.revealing.is_none());
    });
}
/// `loadingPaths`: a folder read for the first time says so until its
/// listing comes back.
#[gpui::test]
fn a_folder_being_read_shows_it_is_loading(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    explorer.update(cx, |e, cx| {
        e.load_workspace(ws.clone(), ws.list(Path::new("")).unwrap(), cx);
        e.set_expanded(Path::new("docs"), true, cx);
        assert!(e.is_loading(Path::new("docs")));
        e.children_loaded(Path::new("docs"), ws.list(Path::new("docs")), cx);
        assert!(!e.is_loading(Path::new("docs")));
    });
}
/// Links resolve against the workspace's complete listing, read in the
/// background: a file in a folder the Explorer never opened is found; the
/// heavy and hidden folders are not listed; a file created since the
/// listing was read resolves at once; a project kept in the background goes
/// on resolving against its own listing.
#[gpui::test]
fn links_resolve_against_the_whole_workspace_listing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("a.md", "a"),
        ("notes/deep/Roadmap.md", "# Roadmap"),
        ("node_modules/pkg/Hidden.md", "x"),
        (".git/Spec.md", "x"),
    ] {
        let path = first.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let a = Workspace::open(first.path()).unwrap();
    let b = Workspace::open(second.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(0));
    let sink = events.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            if matches!(event, SessionEvent::ReferencesChanged) {
                *sink.borrow_mut() += 1;
            }
        })
        .detach()
    });
    let resolve = |explorer: &Entity<ExplorerSession>, cx: &mut TestAppContext, target: &str| {
        explorer.update(cx, |e, _| {
            e.reference_context(&a, Path::new("a.md"))
                .unwrap()
                .resolve(target)
        })
    };
    explorer.update(cx, |e, cx| {
        e.load_workspace(a.clone(), a.list(Path::new("")).unwrap(), cx);
    });
    // The tree alone does not know the unopened folder's file.
    assert!(!resolve(&explorer, cx, "Roadmap").exists);
    cx.run_until_parked();
    assert!(*events.borrow() >= 1, "a read listing refreshes link contexts");
    let found = resolve(&explorer, cx, "Roadmap");
    assert_eq!(found.path.as_deref(), Some("notes/deep/Roadmap.md"));
    // Skipped and hidden folders are not listed: their files are missing.
    for target in ["Hidden", "Spec"] {
        assert_eq!(
            resolve(&explorer, cx, target),
            crate::file_bench::navigation::Resolution::default(),
            "{target}"
        );
    }
    let listed = explorer.update(cx, |e, _| {
        let files = e.workspace_files(&a).unwrap();
        assert!(!files.truncated());
        let mut paths: Vec<_> = files.documents().iter().map(|d| d.path.clone()).collect();
        paths.sort();
        paths
    });
    assert_eq!(listed, ["a.md", "notes/deep/Roadmap.md"]);

    // A file created since: the tree shows it, and links find it before
    // the listing is read again.
    std::fs::write(first.path().join("Fresh.md"), "new").unwrap();
    explorer.update(cx, |e, cx| {
        e.entry_created(
            Path::new(""),
            Some(a.list(Path::new("")).unwrap()),
            Path::new("Fresh.md"),
            cx,
        )
    });
    assert_eq!(
        resolve(&explorer, cx, "Fresh").path.as_deref(),
        Some("Fresh.md")
    );

    // Another project shown: this one's documents keep their listing.
    explorer.update(cx, |e, cx| {
        e.load_workspace(b.clone(), b.list(Path::new("")).unwrap(), cx);
    });
    cx.run_until_parked();
    assert_eq!(
        resolve(&explorer, cx, "Roadmap").path.as_deref(),
        Some("notes/deep/Roadmap.md")
    );
}
/// Backlinks are read from the listing in the background: a document
/// linking from a folder the Explorer never opened counts; a save replaces
/// its source's links at once; a moved target takes its backlinks along on
/// the next listing; a project kept in the background keeps its own.
#[gpui::test]
fn backlinks_follow_the_listing_saves_and_moves(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("Spec.md", "# Spec\n"),
        ("notes/deep/a.md", "# A\n\nSee [[Spec]].\n"),
        ("data/t.csv", "Name,Link,Count\nx,[[Spec]],1\ny,plain,2\n"),
        ("b.md", "nothing yet\n"),
    ] {
        let path = first.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let a = Workspace::open(first.path()).unwrap();
    let b = Workspace::open(second.path()).unwrap();
    let preferences = cx.new(|_| PreferencesStore::memory());
    let explorer = cx.new(|cx| ExplorerSession::new(false, preferences, cx));
    let events = std::rc::Rc::new(std::cell::RefCell::new(0));
    let sink = events.clone();
    cx.update(|cx| {
        cx.subscribe(&explorer, move |_, event: &SessionEvent, _| {
            if matches!(event, SessionEvent::BacklinksChanged) {
                *sink.borrow_mut() += 1;
            }
        })
        .detach()
    });
    let backlinks = |explorer: &Entity<ExplorerSession>, cx: &mut TestAppContext, path: &str| {
        explorer.update(cx, |e, _| {
            let state = e.backlinks(&a).expect("a kept project");
            let index = state.index.expect("an index");
            index
                .backlinks(path)
                .iter()
                .map(|b| (b.source.clone(), b.location.clone()))
                .collect::<Vec<_>>()
        })
    };
    explorer.update(cx, |e, cx| {
        e.load_workspace(a.clone(), a.list(Path::new("")).unwrap(), cx);
        let state = e.backlinks(&a).expect("listing under way");
        assert!(state.index.is_none() && state.building);
    });
    cx.run_until_parked();
    assert!(*events.borrow() >= 1, "a built index is announced");
    use crate::file_bench::navigation::Location;
    assert_eq!(
        backlinks(&explorer, cx, "Spec.md"),
        [
            ("data/t.csv".into(), Location::Cell { row: 1, column: 2 }),
            (
                "notes/deep/a.md".into(),
                Location::Text {
                    line: 3,
                    range: 9..17
                }
            ),
        ]
    );
    explorer.update(cx, |e, _| assert!(!e.backlinks(&a).unwrap().building));

    // A save hands over its text: no listing needed.
    explorer.update(cx, |e, cx| {
        e.backlink_source_saved(&a, Path::new("b.md"), "now [[Spec]]\n", cx)
    });
    cx.run_until_parked();
    assert_eq!(backlinks(&explorer, cx, "Spec.md").len(), 3);

    // The target moves (a file operation re-reads the listing): its
    // backlinks follow.
    std::fs::create_dir(first.path().join("archive")).unwrap();
    std::fs::rename(first.path().join("Spec.md"), first.path().join("archive/Spec.md")).unwrap();
    explorer.update(cx, |e, cx| {
        e.refresh_loaded_folders(cx);
        e.relist(None, cx)
    });
    cx.run_until_parked();
    assert!(backlinks(&explorer, cx, "Spec.md").is_empty());
    assert_eq!(backlinks(&explorer, cx, "archive/Spec.md").len(), 3);

    // Another project shown: this one keeps its backlinks.
    explorer.update(cx, |e, cx| {
        e.load_workspace(b.clone(), b.list(Path::new("")).unwrap(), cx);
    });
    cx.run_until_parked();
    assert_eq!(backlinks(&explorer, cx, "archive/Spec.md").len(), 3);
}
