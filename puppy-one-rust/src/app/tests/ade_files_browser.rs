//! End-to-end integration tests for the ADE View right-sidebar Finder-style
//! 3-view `Files` browser (`Icons` Grid, `List`, `Outline` Tree) matching
//! `ade-computer-identity` v2.1.
use super::*;
use crate::features::settings::AdeFilesView;
use core::prelude::v1::test;

#[gpui::test]
fn ade_files_browser_switches_three_views_navigates_folders_and_drills_into_preview(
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
    let sub = dir.path().join("dashboard");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(dir.path().join("README.md"), "# Workspace\n").unwrap();
    std::fs::write(
        sub.join("dashboard.html"),
        "<!doctype html><html><body><h1>Dashboard</h1></body></html>",
    )
    .unwrap();

    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| !s.explorer.session.read(cx).tree().roots.is_empty()) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "folder failed to list");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open the right Context Drawer on Files: defaults to Icons (Grid) view.
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);

    assert!(cx.debug_bounds("ade-files-toolbar").is_some());
    assert!(cx.debug_bounds("ade-files-nav-back").is_some());
    assert!(cx.debug_bounds("ade-files-nav-forward").is_some());
    assert!(cx.debug_bounds("ade-files-crumbs").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:root").is_some());
    assert!(cx.debug_bounds("ade-files-grid").is_some());
    assert!(
        cx.debug_bounds("ade-files-pathbar").is_none(),
        "streamlined v3.1 removes the redundant bottom path bar"
    );
    assert!(
        cx.debug_bounds("ade-files-count").is_none(),
        "streamlined v3.1 removes the bottom item-count footer"
    );
    assert!(
        cx.debug_bounds("ade-files-view-grid").is_none()
            && cx.debug_bounds("ade-files-view-list").is_none()
            && cx.debug_bounds("ade-files-view-tree").is_none(),
        "low-frequency view switcher lives in `...` and Settings instead of crowding Row 2"
    );
    assert!(cx.debug_bounds("ade-files-item:dashboard").is_some());
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());

    // Clicking the magnifying glass replaces breadcrumbs inline in Row 2 with
    // the search box while keeping Back/Forward on the left; Esc closes it.
    let toolbar_bounds = cx.debug_bounds("ade-files-toolbar").unwrap();
    let search_btn = cx.debug_bounds("ade-files-search-toggle").unwrap().center();
    cx.simulate_click(search_btn, Modifiers::none());
    draw(cx);
    let search_bar = cx
        .debug_bounds("ade-files-search-bar")
        .expect("inline search bar renders inside Row 2");
    assert!(
        search_bar.origin.y >= toolbar_bounds.origin.y
            && search_bar.bottom() <= toolbar_bounds.bottom(),
        "inline search replaces breadcrumbs inside Row 2 without adding a 3rd row"
    );
    assert!(cx.debug_bounds("ade-files-nav-back").is_some());
    assert!(cx.debug_bounds("ade-files-nav-forward").is_some());
    let close_search = cx.debug_bounds("ade-files-search-close").unwrap().center();
    cx.simulate_click(close_search, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-search-bar").is_none());
    assert!(cx.debug_bounds("ade-files-crumbs").is_some());

    // Switch to List view via the `...` overflow menu and verify persistence.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let list_item = cx.debug_bounds("inspector-menu-view-list").unwrap().center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-list").is_some());
    assert!(cx.debug_bounds("ade-files-grid").is_none());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.prefs.store.read(cx).state.ade_files_view, AdeFilesView::List);
    });

    // Switch to Outline (Tree) view via `...`: reuses Explorer where folders
    // use only the disclosure chevron and files render `FileIcon::file`.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let tree_item = cx.debug_bounds("inspector-menu-view-tree").unwrap().center();
    cx.simulate_click(tree_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-tree").is_some());
    assert!(cx.debug_bounds("ade-files-count").is_none());
    assert!(
        cx.debug_bounds("tree-row-glyph:dashboard").is_none(),
        "Tree view folder rows use the disclosure chevron only (no folder glyph)"
    );
    assert!(
        cx.debug_bounds("tree-row-glyph:README.md").is_some(),
        "Tree view file rows render the unified `FileIcon::file` glyph"
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(s.prefs.store.read(cx).state.ade_files_view, AdeFilesView::Tree);
    });

    // Switch back to Icons (Grid) via inline Computer Settings, then return to Files.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let settings_item = cx.debug_bounds("inspector-menu-settings").unwrap().center();
    cx.simulate_click(settings_item, Modifiers::none());
    draw(cx);
    let grid_seg = cx
        .debug_bounds("inspector-settings-view-grid")
        .expect("Files view switcher renders inside Settings")
        .center();
    cx.simulate_click(grid_seg, Modifiers::none());
    draw(cx);
    let files_tab = cx.debug_bounds("inspector-tab-files").unwrap().center();
    cx.simulate_click(files_tab, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-grid").is_some());

    let folder_tile = cx.debug_bounds("ade-files-item:dashboard").unwrap().center();
    cx.simulate_click(folder_tile, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx
            .debug_bounds("ade-files-item:dashboard/dashboard.html")
            .is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "subfolder `dashboard` children did not load"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_some());

    // Back returns to root and Forward returns to `dashboard`.
    let back_btn = cx.debug_bounds("ade-files-nav-back").unwrap().center();
    cx.simulate_click(back_btn, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_none());

    let fwd_btn = cx.debug_bounds("ade-files-nav-forward").unwrap().center();
    cx.simulate_click(fwd_btn, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_some());
    assert!(cx.debug_bounds("ade-files-item:dashboard/dashboard.html").is_some());

    // Click `dashboard.html` -> opens Surface::Preview with Finder back bar.
    let file_tile = cx
        .debug_bounds("ade-files-item:dashboard/dashboard.html")
        .unwrap()
        .center();
    cx.simulate_click(file_tile, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("context-preview-bar").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "file preview did not open from Grid tile"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Preview, cx));
    });

    // Click `< dashboard` in the preview bar -> returns to `dashboard/` in Grid mode.
    let back = cx.debug_bounds("context-preview-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:dashboard/dashboard.html")
            .is_some(),
        "returning from Preview preserves the active folder in FilesBrowser"
    );

    // Click root folder crumb in Row 2 -> returns cleanly to workspace root.
    let root_crumb = cx.debug_bounds("ade-files-crumb:root").unwrap().center();
    cx.simulate_click(root_crumb, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_none());
}

#[gpui::test]
fn ade_files_browser_virtualizes_large_local_folders_and_reuses_directory_cache(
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

    // Create a large local directory with 600 folders + 400 files (1,000 entries).
    let dir = tempfile::tempdir().unwrap();
    for i in 0..600 {
        std::fs::create_dir(dir.path().join(format!("folder-{i:04}"))).unwrap();
    }
    for i in 0..400 {
        std::fs::write(dir.path().join(format!("file-{i:04}.md")), "# note\n").unwrap();
    }

    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| s.explorer.session.read(cx).tree().roots.len() == 1000) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "large folder failed to list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open right sidebar on Files (Grid mode by default).
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    // Second draw settles the initial responsive `pane_width` measurement.
    cx.run_until_parked();
    draw(cx);

    assert!(cx.debug_bounds("ade-files-grid").is_some());
    assert!(cx.debug_bounds("ade-files-item:folder-0000").is_some());
    // Tail entries far below the viewport MUST NOT be laid out or painted!
    assert!(
        cx.debug_bounds("ade-files-item:file-0399.md").is_none(),
        "Grid view must virtualize offscreen items instead of laying out all 1,000 tiles"
    );
    let (rebuilds_initial, grid_rows_painted, _, _) =
        view.read_with(cx, |s, cx| s.sidebar.read(cx).files_browser_metrics(cx));
    assert_eq!(rebuilds_initial, 1, "directory cache built once");
    assert!(
        grid_rows_painted > 0 && grid_rows_painted <= 20,
        "expected O(viewport) Grid rows painted, got {grid_rows_painted}"
    );

    // Scroll deep into the Grid: tail entries become visible, top entries leave
    // the viewport, and `DirectoryCache` is NOT rebuilt during scrolling.
    view.update(cx, |s, cx| {
        s.sidebar
            .update(cx, |sidebar, cx| sidebar.scroll_files_grid_to(180, cx));
    });
    cx.run_until_parked();
    draw(cx);
    let (rebuilds_after_scroll, grid_rows_scrolled, _, _) =
        view.read_with(cx, |s, cx| s.sidebar.read(cx).files_browser_metrics(cx));
    assert_eq!(
        rebuilds_after_scroll, rebuilds_initial,
        "scrolling Grid must not rebuild DirectoryCache"
    );
    assert!(
        grid_rows_scrolled > 0 && grid_rows_scrolled <= 20,
        "scrolled Grid must stay O(viewport), got {grid_rows_scrolled}"
    );
    assert!(cx.debug_bounds("ade-files-item:folder-0000").is_none());

    // Switch to List view: also virtualized O(viewport) with zero extra cache rebuild!
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let list_item = cx.debug_bounds("inspector-menu-view-list").unwrap().center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    assert!(cx.debug_bounds("ade-files-list").is_some());
    assert!(cx.debug_bounds("ade-files-item:folder-0000").is_some());
    assert!(
        cx.debug_bounds("ade-files-item:file-0399.md").is_none(),
        "List view must virtualize offscreen rows instead of laying out all 1,000 rows"
    );
    let (rebuilds_in_list, _, list_rows_painted, _) =
        view.read_with(cx, |s, cx| s.sidebar.read(cx).files_browser_metrics(cx));
    assert_eq!(
        rebuilds_in_list, rebuilds_initial,
        "switching Grid -> List reuses DirectoryCache without re-sorting"
    );
    assert!(
        list_rows_painted > 0 && list_rows_painted <= 40,
        "expected O(viewport) List rows painted, got {list_rows_painted}"
    );

    // Scroll List to row 950 (`file-0350.md`) -> visible window shifts to ~950..975
    // while both row 0 and row 999 stay virtualized offscreen, with zero cache rebuild.
    view.update(cx, |s, cx| {
        s.sidebar
            .update(cx, |sidebar, cx| sidebar.scroll_files_list_to(950, cx));
    });
    cx.run_until_parked();
    draw(cx);
    let (rebuilds_after_list_scroll, _, list_rows_scrolled, _) =
        view.read_with(cx, |s, cx| s.sidebar.read(cx).files_browser_metrics(cx));
    assert_eq!(
        rebuilds_after_list_scroll, rebuilds_initial,
        "scrolling List must not rebuild DirectoryCache"
    );
    assert!(
        list_rows_scrolled > 0 && list_rows_scrolled <= 40,
        "scrolled List must stay O(viewport), got {list_rows_scrolled}"
    );
    assert!(cx.debug_bounds("ade-files-item:folder-0000").is_none());
    assert!(cx.debug_bounds("ade-files-item:file-0350.md").is_some());
    assert!(cx.debug_bounds("ade-files-item:file-0399.md").is_none());

    // Scroll List to the bottom (row 999) -> tail file comes into view cleanly.
    view.update(cx, |s, cx| {
        s.sidebar
            .update(cx, |sidebar, cx| sidebar.scroll_files_list_to(999, cx));
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:file-0399.md").is_some());
}


#[gpui::test]
fn ade_files_browser_grid_motion_and_empty_folder_distinction(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    // Settle the drawer slide cleanly first, then enable motion before testing Grid tiles.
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
    std::fs::create_dir(dir.path().join("empty-box")).unwrap();
    std::fs::create_dir(dir.path().join("full-box")).unwrap();
    std::fs::write(dir.path().join("full-box/notes.md"), "# notes\n").unwrap();
    std::fs::write(dir.path().join("track.mp3"), b"id3").unwrap();

    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| s.explorer.session.read(cx).tree().roots.len() == 3) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "local folder failed to list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Verify Tree distinguishes empty vs populated folders from LocalWorkspace::list.
    view.read_with(cx, |s, cx| {
        let tree = s.explorer.session.read(cx).tree();
        let empty = tree.roots.iter().find(|n| n.name == "empty-box").unwrap();
        let full = tree.roots.iter().find(|n| n.name == "full-box").unwrap();
        assert!(tree.folder_empty(empty), "empty-box should be marked empty");
        assert!(!tree.folder_empty(full), "full-box should be marked populated");
    });

    // Open right sidebar on Files (Grid mode), then enable motion for layered 48px tiles.
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    draw(cx);

    let full_tile = cx.debug_bounds("ade-files-item:full-box").unwrap().center();
    let audio_tile = cx.debug_bounds("ade-files-item:track.mp3").unwrap().center();

    // Hover over audio tile -> renders spinning cassette without panicking.
    cx.simulate_mouse_move(audio_tile, None, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // Click full-box -> plays the 150ms open-crack animation then navigates inside.
    cx.simulate_mouse_move(full_tile, None, Modifiers::none());
    cx.simulate_click(full_tile, Modifiers::none());
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    let nav_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("ade-files-item:full-box/notes.md").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < nav_deadline,
            "Grid open-crack click did not navigate into full-box"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
