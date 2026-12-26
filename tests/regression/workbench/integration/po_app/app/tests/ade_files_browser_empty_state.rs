//! End-to-end GPUI tests for the unified ADE View `FilesBrowser` empty-folder
//! menu-row onboarding shared across Icons (`Grid`), `List`, and `Outline`
//! (`Tree`) views.
use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn ade_files_browser_empty_state_is_unified_across_icons_list_and_tree_and_creates_files(
    cx: &mut TestAppContext,
) {
    check_empty_folder(cx, false);
}

#[gpui::test]
fn afterglow_empty_folder_keeps_file_creation_in_every_view(cx: &mut TestAppContext) {
    check_empty_folder(cx, true);
}

fn check_empty_folder(cx: &mut TestAppContext, custom: bool) {
    let (view, cx) = setup(cx);
    if custom {
        use_afterglow(&view, cx, true);
    }
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let dir = tempfile::tempdir().unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(dir.path().to_path_buf())));
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| s.explorer.session.read(cx).workspace().is_some())
            && !view.read_with(cx, |s, cx| s.files(cx).folder_busy)
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "empty folder failed to list");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open the right Context Drawer on Files (defaults to Icons / Grid view).
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);

    let assert_unified_empty = |cx: &mut VisualTestContext, label: &str| {
        assert!(
            cx.debug_bounds("ade-files-empty").is_some(),
            "{label}: unified empty state container renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-heading").is_some(),
            "{label}: heading renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-create:md").is_some(),
            "{label}: Markdown create row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-create:csv").is_some(),
            "{label}: CSV create row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-create:html").is_some(),
            "{label}: HTML create row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-create:whiteboard").is_some(),
            "{label}: Whiteboard create row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-create:folder").is_some(),
            "{label}: Folder create row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-upload").is_some(),
            "{label}: Import/Upload row renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-drop-hint").is_some(),
            "{label}: quiet drop hint renders"
        );
        assert!(
            cx.debug_bounds("ade-files-empty-connect-agents").is_none(),
            "{label}: no Connect Agent row"
        );
    };

    // 1. Icons (Grid) view shows unified menu-row empty state.
    assert_unified_empty(cx, "Icons");

    // 2. Switching to List view shows the exact same unified empty state.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let list_item = cx.debug_bounds("inspector-menu-view-list").unwrap().center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_unified_empty(cx, "List");

    // 3. Switching to Outline (Tree) view ALSO shows the exact same unified empty state.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let tree_item = cx.debug_bounds("inspector-menu-view-tree").unwrap().center();
    cx.simulate_click(tree_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-tree").is_some());
    assert_unified_empty(cx, "Outline/Tree");

    // 4. Clicking Markdown creates `Untitled.md` immediately and opens it in Preview.
    let md_btn = cx
        .debug_bounds("ade-files-empty-create:md")
        .unwrap()
        .center();
    cx.simulate_click(md_btn, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if dir.path().join("Untitled.md").exists()
            && view.read_with(cx, |s, cx| {
                s.right_shows(Surface::Preview, cx)
                    && s.files(cx).opened().map(|(_, p)| p) == Some(std::path::Path::new("Untitled.md"))
            })
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clicking Markdown in empty state failed to create and preview Untitled.md"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(dir.path().join("Untitled.md").is_file());
    assert!(
        cx.debug_bounds("context-preview-bar").is_some(),
        "Preview breadcrumb bar should render for the newly created Markdown file"
    );
}

#[gpui::test]
fn ade_files_browser_empty_state_creates_from_cached_icons_and_list_views_and_subfolders(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let dir = tempfile::tempdir().unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(dir.path().to_path_buf())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "empty local folder listed", &|s, cx| {
        s.explorer.session.read(cx).workspace().is_some() && !s.files(cx).folder_busy
    });

    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    // Second draw exercises `FilesBrowser.cached(fill())` hit path before clicking.
    draw(cx);

    // 1. Icons (Grid) view: clicking Markdown creates Untitled.md and opens Preview.
    let md_btn = cx
        .debug_bounds("ade-files-empty-create:md")
        .expect("Icons view renders Markdown empty row")
        .center();
    cx.simulate_click(md_btn, Modifiers::none());
    settle_cloud(&view, cx, "Icons empty create opens Untitled.md", &|s, cx| {
        dir.path().join("Untitled.md").is_file()
            && s.right_shows(Surface::Preview, cx)
            && s.files(cx).opened().map(|(_, p)| p) == Some(std::path::Path::new("Untitled.md"))
    });
    assert!(cx.debug_bounds("context-preview-bar").is_some());

    // 2. Navigate back to Files, create an empty subfolder, switch to List view,
    //    enter the subfolder, and verify CSV creation + Folder modal work inside it.
    std::fs::create_dir(dir.path().join("notes")).unwrap();
    let back_btn = cx
        .debug_bounds("context-preview-back")
        .expect("preview back button")
        .center();
    cx.simulate_click(back_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let list_item = cx.debug_bounds("inspector-menu-view-list").unwrap().center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    view.update(cx, |s, cx| {
        s.explorer.session.update(cx, |e, cx| e.refresh_published(cx));
    });
    settle_cloud(&view, cx, "notes subfolder listed", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .find(std::path::Path::new("notes"))
            .is_some()
    });
    draw(cx);

    let notes_row = cx
        .debug_bounds("ade-files-item:notes")
        .expect("notes folder row in List view")
        .center();
    cx.simulate_click(notes_row, Modifiers::none());
    settle_cloud(&view, cx, "notes subfolder loaded", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .loaded_children(std::path::Path::new("notes"))
            .is_some()
    });
    draw(cx);
    draw(cx);

    // Clicking Folder opens the CreateEntryDialog for Entry::Folder.
    let folder_btn = cx
        .debug_bounds("ade-files-empty-create:folder")
        .expect("Folder row in empty subfolder")
        .center();
    cx.simulate_click(folder_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        view.read_with(cx, |s, cx| {
            s.dialogs
                .read(cx)
                .create_form()
                .map(|form| form.read(cx).kind())
        }),
        Some(crate::features::create_new::Entry::Folder)
    );
    view.update_in(cx, |s, w, cx| {
        s.dialogs.update(cx, |d, cx| d.dismiss_top(w, cx));
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    // Clicking CSV in List view inside `notes` creates `notes/Untitled.csv` and opens Preview.
    let csv_btn = cx
        .debug_bounds("ade-files-empty-create:csv")
        .expect("CSV row in empty subfolder")
        .center();
    cx.simulate_click(csv_btn, Modifiers::none());
    settle_cloud(&view, cx, "List subfolder CSV create opens Preview", &|s, cx| {
        dir.path().join("notes/Untitled.csv").is_file()
            && s.right_shows(Surface::Preview, cx)
            && s.files(cx).opened().map(|(_, p)| p)
                == Some(std::path::Path::new("notes/Untitled.csv"))
    });
}

fn empty_cloud_responder(
    hold_put: std::sync::Arc<std::sync::atomic::AtomicBool>,
    fail_put: std::sync::Arc<std::sync::atomic::AtomicBool>,
    list_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    put_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    files: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
) -> po_client::cloud_access::account::Responder {
    use base64::Engine as _;
    use sha2::Digest as _;
    use std::sync::atomic::Ordering;

    std::sync::Arc::new(move |request| {
        let project = "project-a";
        let path = request.path.as_str();
        if path.ends_with("/repository-context") {
            return Ok(serde_json::json!({
                "code": 0,
                "data": {
                    "target": {"kind": "project_root", "project_id": project},
                    "project": {
                        "id": project,
                        "name": "Love seat",
                        "capabilities": ["content.read", "content.write"]
                    },
                    "scope_path": null
                }
            }));
        }
        if path.ends_with("/workbench") {
            return Ok(serde_json::json!({
                "workspace": {
                    "id": "workspace-a",
                    "project_id": project,
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main"
                }
            }));
        }
        if path.ends_with("/workbench/files") {
            list_calls.fetch_add(1, Ordering::SeqCst);
            let entries: Vec<serde_json::Value> = files
                .lock()
                .unwrap()
                .iter()
                .map(|(name, bytes)| {
                    serde_json::json!({
                        "name": name,
                        "kind": "file",
                        "size": bytes.len()
                    })
                })
                .collect();
            return Ok(serde_json::json!({"entries": entries}));
        }
        if path.ends_with("/workbench/file") {
            if request.method == reqwest::Method::PUT {
                put_calls.fetch_add(1, Ordering::SeqCst);
                while hold_put.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                if fail_put.load(Ordering::SeqCst) {
                    return Err(po_client::cloud_access::account::Error::Http(500));
                }
                let body = request.body.as_ref().expect("PUT /file body");
                let rel = body["path"].as_str().unwrap_or("Untitled.md").to_owned();
                let encoded = body["content_base64"].as_str().unwrap_or("");
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .unwrap_or_default();
                let revision = format!("{:x}", sha2::Sha256::digest(&bytes));
                let size = bytes.len();
                files.lock().unwrap().insert(rel, bytes);
                return Ok(serde_json::json!({
                    "revision": revision,
                    "size": size
                }));
            }
            let target = request
                .query
                .iter()
                .find(|(k, _)| k == "path")
                .map(|(_, v)| v.as_str())
                .unwrap_or("Untitled.md");
            let bytes = files
                .lock()
                .unwrap()
                .get(target)
                .cloned()
                .unwrap_or_default();
            return Ok(serde_json::json!({
                "name": target,
                "kind": "file",
                "size": bytes.len(),
                "content_base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
                "revision": format!("{:x}", sha2::Sha256::digest(&bytes)),
            }));
        }
        Ok(serde_json::json!({}))
    })
}

#[gpui::test]
fn ade_files_browser_cloud_empty_state_shows_instant_spinner_creates_in_one_rtt_and_opens_preview(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    let hold_put = Arc::new(AtomicBool::new(false));
    let fail_put = Arc::new(AtomicBool::new(false));
    let list_calls = Arc::new(AtomicUsize::new(0));
    let put_calls = Arc::new(AtomicUsize::new(0));
    let files = Arc::new(Mutex::new(std::collections::BTreeMap::new()));

    let responder = with_catalog(empty_cloud_responder(
        hold_put.clone(),
        fail_put.clone(),
        list_calls.clone(),
        put_calls.clone(),
        files.clone(),
    ));
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    let connected = Arc::new(AtomicBool::new(false));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_with_connection(
            responder,
            connected.clone(),
        );
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });

    view.update_in(cx, |s, w, cx| {
        s.open_cloud_silently("project-a".into(), cx);
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "empty cloud project entered", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.explorer.session.read(cx).workspace().is_some()
    });

    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    draw(cx);

    // A Cloud root offers Upload files and no Connect Agent row.
    assert!(cx.debug_bounds("ade-files-empty-upload").is_some());
    assert!(cx.debug_bounds("ade-files-empty-connect-agents").is_none());

    // Both watch registration and stream connection invalidate the root.
    // Drain the latter even when its OS thread ran after GPUI first parked.
    settle_cloud(&view, cx, "initial subscription connected", &|s, cx| {
        connected.load(Ordering::Acquire) && !s.files(cx).folder_busy
    });
    cx.run_until_parked();
    draw(cx);
    // Gate PUT /file so we can verify frame-0 immediate spinner feedback and 0 pre-list RTTs.
    let lists_before = list_calls.load(Ordering::SeqCst);
    hold_put.store(true, Ordering::SeqCst);
    let md_btn = cx
        .debug_bounds("ade-files-empty-create:md")
        .expect("Cloud empty state renders Markdown row")
        .center();
    cx.simulate_click(md_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    assert!(
        cx.debug_bounds("ade-files-empty-creating").is_some(),
        "clicking Markdown must show immediate frame-0 creating spinner while Cloud PUT is in flight"
    );

    // Wait until the worker actually reaches PUT /file, confirming 0 redundant pre-list GET /files.
    let put_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while put_calls.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < put_deadline,
            "create_untitled did not issue PUT /file"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        list_calls.load(Ordering::SeqCst),
        lists_before,
        "Cloud create_untitled must not perform a redundant pre-list GET /files when Explorer already loaded the folder"
    );

    // Repeat clicks while creating are cleanly ignored without issuing duplicate PUTs.
    let csv_btn = cx
        .debug_bounds("ade-files-empty-create:csv")
        .unwrap()
        .center();
    cx.simulate_click(csv_btn, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(put_calls.load(Ordering::SeqCst), 1);

    // Release PUT /file and confirm Untitled.md opens in Preview with spinner cleared.
    hold_put.store(false, Ordering::SeqCst);
    settle_cloud(&view, cx, "Cloud Untitled.md opened in Preview", &|s, cx| {
        s.right_shows(Surface::Preview, cx)
            && s.files(cx).opened().map(|(_, p)| p) == Some(std::path::Path::new("Untitled.md"))
    });
    assert_eq!(put_calls.load(Ordering::SeqCst), 1);
    assert!(files.lock().unwrap().contains_key("Untitled.md"));
    assert!(cx.debug_bounds("context-preview-bar").is_some());
    assert!(cx.debug_bounds("ade-files-empty-creating").is_none());
    draw(cx);
    assert!(
        cx.debug_bounds("editor-placeholder").is_some(),
        "newly created empty Untitled.md must display the editor placeholder in Preview"
    );
    cx.simulate_input("Hello");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("editor-placeholder").is_none(),
        "typing immediately into newly created Untitled.md must insert text and hide placeholder"
    );
}

#[gpui::test]
fn ade_files_browser_cloud_create_error_breaks_immediately_without_triple_retry(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    let hold_put = Arc::new(AtomicBool::new(false));
    let fail_put = Arc::new(AtomicBool::new(true));
    let list_calls = Arc::new(AtomicUsize::new(0));
    let put_calls = Arc::new(AtomicUsize::new(0));
    let files = Arc::new(Mutex::new(std::collections::BTreeMap::new()));

    let responder = with_catalog(empty_cloud_responder(
        hold_put,
        fail_put,
        list_calls,
        put_calls.clone(),
        files,
    ));
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });

    view.update_in(cx, |s, w, cx| {
        s.open_cloud_silently("project-a".into(), cx);
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "empty cloud project entered", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.explorer.session.read(cx).workspace().is_some()
    });

    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);

    let md_btn = cx
        .debug_bounds("ade-files-empty-create:md")
        .unwrap()
        .center();
    cx.simulate_click(md_btn, Modifiers::none());
    settle_cloud(&view, cx, "fallback CreateEntryDialog opens on 500", &|s, cx| {
        s.dialogs.read(cx).create_form().is_some()
    });
    assert_eq!(
        put_calls.load(Ordering::SeqCst),
        1,
        "non-AlreadyExists Cloud failure must not retry three times"
    );
    assert!(
        view.read_with(cx, |s, cx| s.explorer.session.read(cx).creating().is_none()),
        "creating spinner state clears when falling back to CreateEntryDialog"
    );
}

#[gpui::test]
fn ade_files_browser_cached_preview_target_queues_create_until_cloud_enters(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    let hold_workbench = Arc::new(AtomicBool::new(false));
    let hold_put = Arc::new(AtomicBool::new(false));
    let fail_put = Arc::new(AtomicBool::new(false));
    let list_calls = Arc::new(AtomicUsize::new(0));
    let put_calls = Arc::new(AtomicUsize::new(0));
    let files = Arc::new(Mutex::new(std::collections::BTreeMap::new()));

    let inner = empty_cloud_responder(
        hold_put,
        fail_put,
        list_calls,
        put_calls.clone(),
        files.clone(),
    );
    let responder: po_client::cloud_access::account::Responder = with_catalog(Arc::new({
        let hold_wb = hold_workbench.clone();
        move |request| {
            if request.path.ends_with("/repository-context") || request.path.ends_with("/workbench")
            {
                while hold_wb.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            inner(request)
        }
    }));

    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });

    // 1. Visit Cloud project-a once so ExplorerSession retains its empty tree,
    //    then evict its warm WorkspacePool entry and switch to a local folder.
    let local_dir = tempfile::tempdir().unwrap();
    let local_root = crate::platform::paths::canonical_user_path(local_dir.path()).unwrap();
    std::fs::write(local_root.join("local.md"), "# Local\n").unwrap();

    view.update_in(cx, |s, w, cx| {
        s.open_cloud_silently("project-a".into(), cx);
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "initial cloud enter", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
    });

    view.update_in(cx, |s, w, cx| {
        s.session
            .project
            .update(cx, |p, cx| p.open_project(local_root.clone(), cx));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "switched back to local", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(local_root.as_path())
            && s.hosted_project(cx).is_none()
    });
    if !view.read_with(cx, |s, cx| s.right_shows(Surface::Files, cx)) {
        command(&view, cx, Command::ToggleFiles);
        cx.run_until_parked();
        draw(cx);
    }

    // 2. Evict project-a AFTER the drawer is open and hold /workbench BEFORE
    //    starting the optimistic ADE switch back to Cloud project-a, so
    //    ExplorerSession shows the cached empty tree (`preview_target`) while
    //    `self.files(cx).workspace` is still the local folder.
    hold_workbench.store(true, Ordering::SeqCst);
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.evict_cloud_project("project-a"));
        s.explorer.session.update(cx, |e, cx| {
            e.begin_switch(
                crate::app::explorer::SwitchingTarget::Cloud {
                    project_id: "project-a".into(),
                    label: Some("Love seat".into()),
                },
                cx,
            );
        });
        s.open_cloud_silently("project-a".into(), cx);
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert!(
        view.read_with(cx, |s, cx| s.files(cx).is_preparing()),
        "Cloud switch must still be preparing while /workbench is held (hosted={:?}, root={:?})",
        view.read_with(cx, |s, cx| s.hosted_project(cx)),
        view.read_with(cx, |s, cx| s.workspace_root(cx)),
    );

    // Clicking Markdown while Cloud is still connecting queues the create,
    // shows immediate spinner feedback, and must NOT write into the local folder.
    let md_btn = cx
        .debug_bounds("ade-files-empty-create:md")
        .expect("cached empty Cloud tree renders Markdown row")
        .center();
    cx.simulate_click(md_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let diag = view.read_with(cx, |s, cx| {
        format!(
            "creating={:?} pending_create={:?} preview={:?} switching={:?} hosted={:?} opening={:?} modal={} dialogs={:?} files_err={:?} right_files={}",
            s.explorer.session.read(cx).creating().map(|(p, e)| (p.to_path_buf(), e)),
            s.session.project.read(cx).record.pending_create,
            s.explorer.session.read(cx).preview_target(),
            s.explorer.session.read(cx).switching_target(),
            s.hosted_project(cx),
            s.files(cx).cloud_opening(),
            s.modal(cx),
            s.dialog_names(cx),
            s.files(cx).error,
            s.right_shows(Surface::Files, cx),
        )
    });
    assert!(
        cx.debug_bounds("ade-files-empty-creating").is_some(),
        "queued create shows immediate spinner while target Cloud workspace connects: {diag}"
    );
    assert!(
        !local_root.join("Untitled.md").exists(),
        "queued Cloud create must never write into the previous local workspace"
    );

    // 3. Once Cloud finishes entering, the queued create executes on project-a
    //    and opens Untitled.md in Preview.
    hold_workbench.store(false, Ordering::SeqCst);
    settle_cloud(&view, cx, "queued create lands on Cloud project-a", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.right_shows(Surface::Preview, cx)
            && s.files(cx).opened().map(|(_, p)| p) == Some(std::path::Path::new("Untitled.md"))
    });
    assert!(!local_root.join("Untitled.md").exists());
    assert!(files.lock().unwrap().contains_key("Untitled.md"));
    assert_eq!(put_calls.load(Ordering::SeqCst), 1);
}
