//! End-to-end GPUI tests for right-click context menus inside the ADE View
//! right-sidebar `FilesBrowser` (Icons Grid, List, Search, and Empty Folder).
use super::*;
use core::prelude::v1::test;

fn right_click(cx: &mut VisualTestContext, pos: Point<Pixels>) {
    cx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

fn menu_item_selector(key: &str) -> &'static str {
    Box::leak(format!("menu-item:{}", crate::localization::t(key)).into_boxed_str())
}

#[gpui::test]
fn ade_files_browser_icons_list_search_and_nested_folder_right_click_reuse_explorer_menu(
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
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let dashboard = root.join("dashboard");
    let nested = dashboard.join("nested");
    let empty = root.join("empty");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(root.join("README.md"), "# Workspace\n").unwrap();
    std::fs::write(dashboard.join("report.md"), "# Report\n").unwrap();

    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())));
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| {
            s.workspace_root(cx).as_deref() == Some(root.as_path())
                && !s.explorer.session.read(cx).tree().roots.is_empty()
        }) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "folder failed to list");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open the right Context Drawer on Files (defaults to Icons / Grid view).
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-grid").is_some());

    let explorer = view.read_with(cx, |s, _| s.explorer.view.clone());

    // 1. Icons (Grid) view: right-clicking a file tile opens the exact Explorer
    //    node action menu (no per-tile `⋮` button needed).
    let readme_tile = cx
        .debug_bounds("ade-files-item:README.md")
        .expect("README.md tile renders in Icons view");
    right_click(cx, readme_tile.center());

    let rename_sel = menu_item_selector("workspace.node.rename");
    let copy_path_sel = menu_item_selector("workspace.node.copyPath");
    let change_type_sel = menu_item_selector("workspace.node.changeType");
    let new_entry_sel = menu_item_selector("workspace.node.newFileOrFolder");

    assert!(
        cx.debug_bounds(rename_sel).is_some(),
        "Icons right-click renders the shared Explorer Rename menu item"
    );
    for key in ["ade.transfer.copy", "ade.transfer.move"] {
        assert!(cx.debug_bounds(menu_item_selector(key)).is_some());
    }
    assert!(cx.debug_bounds(menu_item_selector("ade.transfer.download")).is_none());
    assert!(cx.debug_bounds(copy_path_sel).is_some());
    assert!(cx.debug_bounds(change_type_sel).is_some());
    assert!(
        cx.debug_bounds(new_entry_sel).is_none(),
        "file context menu does not show folder-only create item"
    );
    explorer.read_with(cx, |e, cx| {
        let labels = e.open_menu_labels(cx);
        assert!(labels.contains(&crate::localization::t("workspace.node.pin").to_owned()));
        assert!(labels.contains(&crate::localization::t("workspace.node.copyPath").to_owned()));
        assert!(labels.contains(&crate::localization::t("workspace.node.rename").to_owned()));
        assert!(labels.contains(&crate::localization::t("workspace.node.changeType").to_owned()));
    });

    // Clicking Rename from the popped-up menu invokes the shared Rename flow
    // and dismisses the context menu.
    let rename_center = cx.debug_bounds(rename_sel).unwrap().center();
    cx.simulate_click(rename_center, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    explorer.read_with(cx, |e, _| {
        assert!(
            e.menu().is_none(),
            "clicking a menu action dismisses the context menu"
        );
    });
    assert!(
        cx.debug_bounds(rename_sel).is_none(),
        "dismissed context menu is removed from the overlay"
    );
    // Close the opened Rename modal before continuing.
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    // 2. Icons (Grid) view: drill into `dashboard/` while `dashboard/` stays
    //    collapsed in the Tree projection, then right-click the nested folder
    //    `dashboard/nested` and verify it opens the FOLDER menu (not file menu).
    let folder_tile = cx.debug_bounds("ade-files-item:dashboard").unwrap().center();
    cx.simulate_click(folder_tile, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("ade-files-item:dashboard/nested").is_some()
            && cx.debug_bounds("ade-files-item:dashboard/report.md").is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "nested dashboard folder failed to load in Icons view"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let nested_tile = cx
        .debug_bounds("ade-files-item:dashboard/nested")
        .unwrap()
        .center();
    right_click(cx, nested_tile);
    for key in [
        "ade.transfer.copy",
        "ade.transfer.move",
        "ade.transfer.upload",
        "ade.transfer.uploadFolder",
    ] {
        assert!(
            cx.debug_bounds(menu_item_selector(key)).is_some(),
            "missing folder action {key}"
        );
    }
    assert!(
        cx.debug_bounds(new_entry_sel).is_some(),
        "nested folder inside a collapsed Tree parent must still show folder actions"
    );
    assert!(
        cx.debug_bounds(change_type_sel).is_none(),
        "nested folder must not show file-only Change file type action"
    );
    explorer.read_with(cx, |e, cx| {
        let labels = e.open_menu_labels(cx);
        assert!(labels.contains(&crate::localization::t("workspace.node.newFileOrFolder").to_owned()));
        assert!(!labels.contains(&crate::localization::t("workspace.node.pin").to_owned()));
    });

    // Escape closes the context menu cleanly.
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds(new_entry_sel).is_none());

    // 3. Empty canvas right-click inside `dashboard/` opens the Create menu for `dashboard`.
    let grid_bounds = cx.debug_bounds("ade-files-grid").unwrap();
    let empty_spot = point(
        grid_bounds.right() - px(16.),
        grid_bounds.bottom() - px(16.),
    );
    right_click(cx, empty_spot);
    explorer.read_with(cx, |e, _| {
        assert_eq!(
            e.menu().map(|m| m.kind.clone()),
            Some(explorer::MenuKind::Create {
                parent: PathBuf::from("dashboard")
            })
        );
    });
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    // 4. List view: switch via the overflow menu and verify right-clicking a
    //    row opens the exact same node context menu.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let list_item = cx.debug_bounds("inspector-menu-view-list").unwrap().center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-list").is_some());

    let report_row = cx
        .debug_bounds("ade-files-item:dashboard/report.md")
        .expect("report.md renders in List view")
        .center();
    right_click(cx, report_row);
    assert!(cx.debug_bounds(rename_sel).is_some());
    assert!(cx.debug_bounds(change_type_sel).is_some());
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    // 5. Search results: typing a query and right-clicking a match opens the
    //    shared node context menu.
    let search_btn = cx.debug_bounds("ade-files-search-toggle").unwrap().center();
    cx.simulate_click(search_btn, Modifiers::none());
    draw(cx);
    cx.simulate_input("report");
    cx.run_until_parked();
    draw(cx);
    let search_hit = cx
        .debug_bounds("ade-files-search-hit:dashboard/report.md")
        .expect("report.md appears in Search results")
        .center();
    right_click(cx, search_hit);
    assert!(cx.debug_bounds(rename_sel).is_some());
    assert!(cx.debug_bounds(copy_path_sel).is_some());
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    let close_search = cx.debug_bounds("ade-files-search-close").unwrap().center();
    cx.simulate_click(close_search, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // 6. Empty folder: navigating into `empty/` and right-clicking opens Create menu for `empty`.
    let root_crumb = cx.debug_bounds("ade-files-crumb:root").unwrap().center();
    cx.simulate_click(root_crumb, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let empty_row = cx
        .debug_bounds("ade-files-item:empty")
        .expect("empty folder renders at root")
        .center();
    cx.simulate_click(empty_row, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        // The empty state itself: a folder still being read has no list
        // either, and its body offers no menu yet.
        if cx.debug_bounds("ade-files-crumb:empty").is_some()
            && cx.debug_bounds("ade-files-list").is_none()
            && cx.debug_bounds("ade-files-empty").is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "empty folder failed to load"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let toolbar = cx.debug_bounds("ade-files-toolbar").unwrap();
    let empty_body_point = point(toolbar.center().x, toolbar.bottom() + px(80.));
    right_click(cx, empty_body_point);
    explorer.read_with(cx, |e, _| {
        assert_eq!(
            e.menu().map(|m| m.kind.clone()),
            Some(explorer::MenuKind::Create {
                parent: PathBuf::from("empty")
            })
        );
    });
}

#[gpui::test]
fn transfer_picker_cancels_then_copies_saved_bytes_to_the_chosen_native_folder(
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
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let dashboard = root.join("dashboard");
    let nested = dashboard.join("nested");
    let empty = root.join("empty");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(root.join("README.md"), "# Workspace\n").unwrap();
    std::fs::write(dashboard.join("report.md"), "# Report\n").unwrap();

    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())));
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| {
            s.workspace_root(cx).as_deref() == Some(root.as_path())
                && !s.explorer.session.read(cx).tree().roots.is_empty()
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "folder failed to list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open the right Context Drawer on Files (defaults to Icons / Grid view).
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-grid").is_some());

    let source = root.join("README.md");
    let trigger = |cx: &mut VisualTestContext| {
        let tile = cx.debug_bounds("ade-files-item:README.md").unwrap();
        right_click(cx, tile.center());
        let button = cx
            .debug_bounds(menu_item_selector("ade.transfer.copy"))
            .unwrap();
        cx.simulate_click(button.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        let local = cx
            .debug_bounds("transfer-location-0")
            .expect("local computer");
        cx.simulate_click(local.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.did_prompt_for_paths());
    };
    trigger(cx);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    draw(cx);
    assert!(view.read_with(cx, |s, cx| s.transfers.read(cx).idle()));
    trigger(cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.multiple && !options.files);
        Some(vec![empty.clone()])
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        std::fs::read(empty.join("README.md")).unwrap(),
        std::fs::read(source).unwrap()
    );
    assert_eq!(view.read_with(cx, |s, cx| s.workspace_root(cx)), Some(root));
}
