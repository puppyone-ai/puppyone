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
    check_drawer_navigation(cx, false);
}

#[gpui::test]
fn afterglow_drawer_controls_keep_the_same_navigation_and_preview(cx: &mut TestAppContext) {
    check_drawer_navigation(cx, true);
}

// Folder listings arrive on the I/O worker. Parking GPUI alone does not
// guarantee that the shell has received and painted the next directory.
fn wait_for_file_tile(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    target: &'static str,
) -> gpui::Point<gpui::Pixels> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if let Some(bounds) = cx.debug_bounds(target) {
            return bounds.center();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "missing file tile: {target}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn check_drawer_navigation(cx: &mut TestAppContext, custom: bool) {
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
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let sub = root.join("dashboard");
    std::fs::create_dir(&sub).unwrap();
    std::fs::create_dir(sub.join("reports")).unwrap();
    std::fs::write(
        sub.join("reports/weekly-report-with-a-very-long-filename.md"),
        "# Report",
    )
    .unwrap();
    std::fs::write(root.join("README.md"), "# Workspace\n").unwrap();
    std::fs::write(
        sub.join("dashboard.html"),
        "<!doctype html><html><body><h1>Dashboard</h1></body></html>",
    )
    .unwrap();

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

    // Open the right Context Drawer on Files: defaults to Icons (Grid) view.
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);

    if custom {
        let tab = cx.debug_bounds("inspector-tab-files").unwrap();
        let crumbs = cx.debug_bounds("ade-files-crumbs").unwrap();
        let drawer = cx.debug_bounds("ade-files-browser").unwrap();
        assert!(tab.top() > crumbs.bottom());
        assert!(
            crumbs.top() - drawer.top() < px(40.),
            "{crumbs:?} in {drawer:?}"
        );
        assert!(cx.debug_bounds("ade-files-grid").unwrap().top() - drawer.top() < px(96.));
        for (button, expected) in [
            ("ade-view-list", "ade-files-list"),
            ("ade-view-tree", "ade-files-tree"),
            ("ade-view-grid", "ade-files-grid"),
        ] {
            let b = cx.debug_bounds(button).unwrap();
            cx.simulate_click(b.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert!(cx.debug_bounds(expected).is_some(), "{expected}");
        }
    } else {
        assert!(cx.debug_bounds("ade-files-toolbar").is_some());
    }
    assert!(cx.debug_bounds("ade-files-nav-back").is_some());
    assert!(cx.debug_bounds("ade-files-nav-forward").is_some());
    assert!(cx.debug_bounds("ade-files-crumbs").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:root").is_some());
    assert!(
        cx.debug_bounds("ade-files-crumb-root-mark").is_none(),
        "an open folder's root crumb keeps its own name"
    );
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

    // The resource row holds Back/Forward/Search. Searching replaces the
    // folder breadcrumb, leaving the resource controls in place.
    let toolbar_bounds = cx
        .debug_bounds(if custom {
            "ade-files-browser"
        } else {
            "ade-files-toolbar"
        })
        .unwrap();
    let search_btn = cx.debug_bounds("ade-files-search-toggle").unwrap().center();
    if !custom {
        let resources = cx.debug_bounds("inspector-resource-row").unwrap();
        for item in [
            "ade-files-nav-back",
            "ade-files-nav-forward",
            "inspector-tab-files",
        ] {
            assert!(resources.contains(&cx.debug_bounds(item).unwrap().center()));
        }
        assert!(resources.contains(&search_btn));
        assert!(search_btn.y < toolbar_bounds.top());
    }
    cx.simulate_click(search_btn, Modifiers::none());
    draw(cx);
    let search_bar = cx
        .debug_bounds("ade-files-search-bar")
        .expect("search bar replaces the folder path");
    assert!(
        search_bar.origin.y >= toolbar_bounds.origin.y
            && search_bar.bottom() <= toolbar_bounds.bottom(),
        "search uses the breadcrumb space without shifting the list"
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
    let list_item = cx
        .debug_bounds("inspector-menu-view-list")
        .unwrap()
        .center();
    cx.simulate_click(list_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-list").is_some());
    assert!(cx.debug_bounds("ade-files-grid").is_none());
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.ade_files_view,
            AdeFilesView::List
        );
    });

    // Switch to Outline (Tree) view via `...`: reuses Explorer where folders
    // use only the disclosure chevron and files render `FileIcon::file`.
    let more_btn = cx.debug_bounds("inspector-computer-more").unwrap().center();
    cx.simulate_click(more_btn, Modifiers::none());
    draw(cx);
    let tree_item = cx
        .debug_bounds("inspector-menu-view-tree")
        .unwrap()
        .center();
    cx.simulate_click(tree_item, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-tree").is_some());
    assert!(cx.debug_bounds("ade-files-count").is_none());
    // The native view only has the disclosure. Afterglow explicitly
    // requests a glyph for folders too. Both bind to the same folder.
    assert_eq!(
        cx.debug_bounds("tree-row-glyph:dashboard").is_some(),
        custom
    );
    if custom {
        let first = cx.debug_bounds("tree-row-name:dashboard").unwrap();
        let second = cx.debug_bounds("tree-row-name:README.md").unwrap();
        assert!(
            (f32::from(second.center().y - first.center().y).abs() - 36.).abs() < 1.0,
            "{first:?} {second:?}"
        );
    }
    assert!(
        cx.debug_bounds("tree-row-glyph:README.md").is_some(),
        "Tree view file rows render the unified `FileIcon::file` glyph"
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.ade_files_view,
            AdeFilesView::Tree
        );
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

    let folder_tile = cx
        .debug_bounds("ade-files-item:dashboard")
        .unwrap()
        .center();
    cx.simulate_click(folder_tile, Modifiers::none());
    wait_for_file_tile(&view, cx, "ade-files-item:dashboard/dashboard.html");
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
    assert!(
        cx.debug_bounds("ade-files-item:dashboard/dashboard.html")
            .is_some()
    );

    // Click `dashboard.html` -> opens Surface::Preview keeping the exact same
    // Row 2 `<` `>` + `root › dashboard › dashboard.html` breadcrumb format.
    let folder_path = cx.debug_bounds("ade-files-crumb:dashboard").unwrap();
    let files_bar = cx.debug_bounds("ade-files-toolbar");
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
    assert!(
        cx.debug_bounds("context-preview-forward").is_some(),
        "preview header keeps the back/forward pair"
    );
    assert!(
        cx.debug_bounds("ade-files-crumb:root").is_some()
            && cx.debug_bounds("ade-files-crumb:dashboard").is_some()
            && cx
                .debug_bounds("ade-files-crumb:dashboard/dashboard.html")
                .is_some(),
        "preview header keeps the full folder › file breadcrumb trail"
    );

    let parent = cx.debug_bounds("ade-files-crumb:dashboard").unwrap();
    let file = cx.debug_bounds("ade-files-crumb:dashboard/dashboard.html").unwrap();
    let trail = cx.debug_bounds("context-preview-crumbs").unwrap();
    assert_eq!(folder_path.size.height, parent.size.height, "path type stays stable");
    assert_eq!(parent.size.height, file.size.height);
    assert!(file.right() <= trail.right() + px(1.), "{file:?} outside {trail:?}");
    if !custom {
        let preview = cx.debug_bounds("context-preview-bar").unwrap();
        assert_eq!(files_bar.unwrap().size.height, preview.size.height);
        assert_eq!(back_btn, cx.debug_bounds("context-preview-back").unwrap().center());
        assert_eq!(fwd_btn, cx.debug_bounds("context-preview-forward").unwrap().center());
        assert_eq!(folder_path.center().y, parent.center().y);
    }
    if custom {
        let panel = cx.debug_bounds("context-preview-bar").unwrap();
        let back = cx.debug_bounds("context-preview-back").unwrap();
        assert!(
            back.top() > panel.center().y,
            "custom navigation sits below the live editor"
        );
    }
    // Click `<` Back in the preview bar -> returns to `dashboard/` in Grid mode,
    // and `>` Forward re-opens `dashboard.html`.
    let back = cx.debug_bounds("context-preview-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:dashboard/dashboard.html")
            .is_some(),
        "returning from Preview preserves the active folder in FilesBrowser"
    );
    let fwd_to_file = cx.debug_bounds("ade-files-nav-forward").unwrap().center();
    cx.simulate_click(fwd_to_file, Modifiers::none());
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
            "clicking Forward in Files did not reopen backed-out preview file"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Click root folder crumb directly inside Preview -> jumps cleanly to workspace root.
    let root_crumb = cx.debug_bounds("ade-files-crumb:root").unwrap().center();
    cx.simulate_click(root_crumb, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_none());

    if !custom {
        // At minimum drawer width a long leaf stays visible and all parents remain reachable.
        view.update(cx, |s, cx| {
            s.panes.update(cx, |p, cx| {
                let mut stored = p.stored();
                stored.right_width = 320.;
                p.restore(stored, cx);
            });
        });
        cx.run_until_parked();
        draw(cx);
        for target in [
            "ade-files-item:dashboard",
            "ade-files-item:dashboard/reports",
            "ade-files-item:dashboard/reports/weekly-report-with-a-very-long-filename.md",
        ] {
            let pos = wait_for_file_tile(&view, cx, target);
            cx.simulate_click(pos, Modifiers::none());
            cx.run_until_parked();
            draw(cx);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.debug_bounds("context-preview-bar").is_none() {
            view.update_in(cx, |s, w, cx| s.receive(w, cx));
            cx.run_until_parked();
            draw(cx);
            assert!(std::time::Instant::now() < deadline, "long filename did not open");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let file = cx
            .debug_bounds(
                "ade-files-crumb:dashboard/reports/weekly-report-with-a-very-long-filename.md",
            )
            .unwrap();
        let path = cx.debug_bounds("context-preview-crumbs").unwrap();
        let more = cx.debug_bounds("context-preview-crumb-ellipsis").expect("collapsed ancestors");
        assert!(more.right() < file.left() && file.right() <= path.right() + px(1.));
        assert_eq!(file.size.height, folder_path.size.height);
        cx.simulate_click(more.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("ade-files-crumb-menu:root").is_some());
        let folder = cx.debug_bounds("ade-files-crumb-menu:dashboard").unwrap();
        cx.simulate_click(folder.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("ade-files-item:dashboard/dashboard.html").is_some());
    }
}

/// The root crumb never repeats a name the drawer already shows above it.
/// With no project open, the Files resource row also serves as the root.
#[gpui::test]
fn the_root_crumb_never_repeats_the_drawer_header(cx: &mut TestAppContext) {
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
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);

    assert!(view.read_with(cx, |s, cx| s.workspace_root(cx).is_none()));
    assert!(cx.debug_bounds("ade-files-crumb:root").is_none());
    assert!(cx.debug_bounds("ade-files-toolbar").is_none());
    let resources = cx.debug_bounds("inspector-resource-row").unwrap();
    for item in [
        "inspector-tab-files",
        "ade-files-nav-back",
        "ade-files-nav-forward",
        "ade-files-search-toggle",
    ] {
        assert!(resources.contains(&cx.debug_bounds(item).unwrap().center()));
    }
    let search = cx.debug_bounds("ade-files-search-toggle").unwrap().center();
    cx.simulate_click(search, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-search-bar").is_some());
    assert_eq!(cx.debug_bounds("inspector-resource-row"), Some(resources));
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

#[gpui::test]
fn ade_files_browser_grid_plan_a_fixed_pitch_and_reflow_glide(cx: &mut TestAppContext) {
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
    for i in 0..12 {
        std::fs::write(dir.path().join(format!("file-{i:02}.md")), "# note
").unwrap();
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
        if view.read_with(cx, |s, cx| s.explorer.session.read(cx).tree().roots.len() == 12) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "local folder failed to list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Open right sidebar on Files (Grid mode) at 365px -> grid width = 364px -> 4 columns.
    command(&view, cx, Command::ToggleFiles);
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            let mut stored = p.stored();
            stored.right_width = 365.;
            p.restore(stored, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    let b0 = cx.debug_bounds("ade-files-item:file-00.md").unwrap();
    let b1 = cx.debug_bounds("ade-files-item:file-01.md").unwrap();
    let b4 = cx.debug_bounds("ade-files-item:file-04.md").unwrap();
    assert!(
        (f32::from(b0.size.width) - 82.).abs() < 0.5,
        "Plan A tile width must be fixed 82px, got {:?}",
        b0.size.width
    );
    assert!(
        (f32::from(b1.origin.x - b0.origin.x) - 86.).abs() < 0.5,
        "Plan A horizontal pitch must be fixed 86px (82+4), got {:?}",
        b1.origin.x - b0.origin.x
    );
    assert!(
        (f32::from(b4.origin.x - b0.origin.x)).abs() < 0.5
            && (f32::from(b4.origin.y - b0.origin.y) - 85.).abs() < 0.5,
        "file-04 must start at row 1 col 0 in a 4-col grid"
    );

    // Drag right sidebar wider to 430px (still below the 5-col breakpoint of 446px):
    // extra width stays on the right; tile width and horizontal spacing must NOT stretch.
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.begin_drag(crate::app::panes::Side::End, gpui::point(px(915.), px(200.)), cx);
            p.move_drag(gpui::point(px(850.), px(200.)), cx);
        });
    });
    draw(cx);

    let b0_wide = cx.debug_bounds("ade-files-item:file-00.md").unwrap();
    let b1_wide = cx.debug_bounds("ade-files-item:file-01.md").unwrap();
    let b4_wide = cx.debug_bounds("ade-files-item:file-04.md").unwrap();
    assert!(
        (f32::from(b0_wide.size.width) - 82.).abs() < 0.5,
        "widening within 4-col range must keep tile width fixed at 82px, got {:?}",
        b0_wide.size.width
    );
    assert!(
        (f32::from(b1_wide.origin.x - b0_wide.origin.x) - 86.).abs() < 0.5,
        "widening within 4-col range must keep horizontal pitch fixed at 86px, got {:?}",
        b1_wide.origin.x - b0_wide.origin.x
    );
    assert!(
        (f32::from(b4_wide.origin.y - b0_wide.origin.y) - 85.).abs() < 0.5,
        "file-04 must still be on row 1 at 430px"
    );

    // Enable motion and drag across the 5-column breakpoint (+100px -> 465px) in ONE frame:
    // file-04 moves into row 0 col 4 and starts gliding from its old slot (0, 85) with zero 1-frame lag.
    cx.update(|_, cx| cx.set_reduce_motion(false));
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.move_drag(gpui::point(px(815.), px(200.)), cx);
        });
    });
    draw(cx);

    let b0_glide = cx.debug_bounds("ade-files-item:file-00.md").unwrap();
    let b4_glide = cx.debug_bounds("ade-files-item:file-04.md").unwrap();
    assert!(
        f32::from(b4_glide.origin.y - b0_glide.origin.y) > 40.
            && f32::from(b4_glide.origin.x - b0_glide.origin.x) < 200.,
        "on frame 0 of 4 -> 5 reflow, file-04 should start gliding near its old (0, 85) slot, got dx={:?} dy={:?}",
        b4_glide.origin.x - b0_glide.origin.x,
        b4_glide.origin.y - b0_glide.origin.y
    );

    // After the 240ms glide completes, file-04 settles cleanly at row 0 col 4 (344, 0).
    std::thread::sleep(std::time::Duration::from_millis(260));
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.end_drag(true, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    let b0_done = cx.debug_bounds("ade-files-item:file-00.md").unwrap();
    let b4_done = cx.debug_bounds("ade-files-item:file-04.md").unwrap();
    assert!(
        (f32::from(b4_done.origin.x - b0_done.origin.x) - 4. * 86.).abs() < 0.5
            && (f32::from(b4_done.origin.y - b0_done.origin.y)).abs() < 0.5,
        "after 240ms glide, file-04 must settle at row 0 col 4 (344, 0), got dx={:?} dy={:?}",
        b4_done.origin.x - b0_done.origin.x,
        b4_done.origin.y - b0_done.origin.y
    );

    // Under Reduce Motion, narrowing 5 -> 4 snaps directly on the same frame with zero glide.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            let mut stored = p.stored();
            stored.right_width = 365.;
            p.restore(stored, cx);
        });
    });
    draw(cx);

    let b0_rm = cx.debug_bounds("ade-files-item:file-00.md").unwrap();
    let b4_rm = cx.debug_bounds("ade-files-item:file-04.md").unwrap();
    assert!(
        (f32::from(b4_rm.origin.x - b0_rm.origin.x)).abs() < 0.5
            && (f32::from(b4_rm.origin.y - b0_rm.origin.y) - 85.).abs() < 0.5,
        "under Reduce Motion, narrowing 5 -> 4 must snap immediately to (0, 85), got dx={:?} dy={:?}",
        b4_rm.origin.x - b0_rm.origin.x,
        b4_rm.origin.y - b0_rm.origin.y
    );
}

#[gpui::test]
fn ade_files_browser_opens_markdown_and_image_previews_and_returns_cleanly(
    cx: &mut TestAppContext,
) {
    check_live_editor(cx,false);
}

#[gpui::test]
fn afterglow_changes_the_preview_frame_without_reopening_markdown_or_images(
    cx: &mut TestAppContext,
) {
    check_live_editor(cx, true);
}

fn check_live_editor(cx: &mut TestAppContext, custom: bool) {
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
    std::fs::create_dir_all(root.join("notes")).unwrap();
    std::fs::create_dir_all(root.join("media")).unwrap();
    std::fs::write(root.join("notes/guide.md"), "# Guide\n\nHello preview").unwrap();
    let img = image::RgbaImage::from_pixel(16, 12, image::Rgba([220, 60, 40, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(root.join("media/sample.png"), png.into_inner()).unwrap();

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

    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    // Second draw settles the initial responsive `pane_width` measurement.
    cx.run_until_parked();
    draw(cx);

    // 1. Open `notes/guide.md` in Right Sidebar Preview and return.
    let notes_tile = cx.debug_bounds("ade-files-item:notes").unwrap().center();
    cx.simulate_click(notes_tile, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("ade-files-item:notes/guide.md").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "notes subfolder did not list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let md_tile = cx
        .debug_bounds("ade-files-item:notes/guide.md")
        .unwrap()
        .center();
    cx.simulate_click(md_tile, Modifiers::none());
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
            "markdown preview did not open"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Preview, cx)));
    if custom {
        settle_cloud(&view, cx, "loaded Markdown", &|s, cx| {
            s.session.docs.read(cx).opened().is_some() && !s.files(cx).busy()
        });
        let identity = |s: &Shell, cx: &App| {
            (
                s.editor.entity_id(),
                s.editor.read(cx).front.entity_id(),
                s.session.docs.read(cx).active_slot(),
            )
        };
        let paper =
            |s: &Shell, cx: &App| s.editor.read(cx).front.read(cx).editor_paper_for_test(cx);
        let insets =
            |s: &Shell, cx: &App| s.editor.read(cx).front.read(cx).editor_insets_for_test(cx);
        let balanced = crate::file_bench::engines::view::style::Edges::new(18., 20., 48., 20.);
        assert_eq!(view.read_with(cx, insets), Some(balanced));
        let native = view.read_with(cx, paper).unwrap();
        let original = view.read_with(cx, identity);
        let before = cx.debug_bounds("context-preview-back").unwrap();
        use_afterglow(&view, cx, true);
        assert_eq!(view.read_with(cx, identity), original);
        let custom_paper = crate::features::ui_templates::afterglow_skin()
            .reading_style()
            .paper
            .unwrap();
        assert_ne!(custom_paper, native);
        assert_eq!(view.read_with(cx, paper), Some(custom_paper));
        assert_ne!(view.read_with(cx, insets), Some(balanced));
        use_afterglow(&view, cx, false);
        assert_eq!(view.read_with(cx, paper), Some(native));
        assert_eq!(view.read_with(cx, insets), Some(balanced));
        use_afterglow(&view, cx, true);
        assert_eq!(view.read_with(cx, identity), original);
        assert!(cx.debug_bounds("context-preview-back").unwrap().top() > before.bottom());
    } else {
        settle_cloud(&view, cx, "loaded Markdown", &|s, cx| {
            s.session.docs.read(cx).opened().is_some() && !s.files(cx).busy()
        });
        let insets =
            |s: &Shell, cx: &App| s.editor.read(cx).front.read(cx).editor_insets_for_test(cx);
        let balanced = crate::file_bench::engines::view::style::Edges::new(18., 20., 48., 20.);
        assert_eq!(view.read_with(cx, insets), Some(balanced));
        command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
        cx.run_until_parked();
        draw(cx);
        let files_insets = view.read_with(cx, insets).unwrap();
        assert_eq!(
            (files_insets.left, files_insets.right, files_insets.bottom),
            (63., 63., 48.)
        );
        assert!(
            files_insets.top >= 48.,
            "Files view restores standard top inset: {files_insets:?}"
        );
        command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
        cx.run_until_parked();
        draw(cx);
        assert_eq!(view.read_with(cx, insets), Some(balanced));
    }
    // Unified Row 2 breadcrumb path bar format: `<` `>` + `root › notes › guide.md`.
    assert!(cx.debug_bounds("context-preview-forward").is_some());
    assert!(cx.debug_bounds("context-preview-crumbs").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:root").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:notes").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:notes/guide.md").is_some());

    // `<` returns to `Files` in `notes/` AND arms `>` Forward to re-open `guide.md`.
    let back = cx.debug_bounds("context-preview-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:notes/guide.md").is_some());

    // Clicking `>` Forward in `Files` re-opens `notes/guide.md` in Preview.
    let fwd = cx.debug_bounds("ade-files-nav-forward").unwrap().center();
    cx.simulate_click(fwd, Modifiers::none());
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
            "forward did not reopen markdown preview"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Preview, cx)));

    // 2. Clicking the root breadcrumb directly inside Preview exits to root in `Files`,
    //    then drill into `media/` and open `sample.png`.
    let root_crumb = cx.debug_bounds("ade-files-crumb:root").unwrap().center();
    cx.simulate_click(root_crumb, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:media").is_some());
    let media_tile = cx.debug_bounds("ade-files-item:media").unwrap().center();
    cx.simulate_click(media_tile, Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("ade-files-item:media/sample.png").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "media subfolder did not list"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let png_tile = cx
        .debug_bounds("ade-files-item:media/sample.png")
        .unwrap()
        .center();
    cx.simulate_click(png_tile, Modifiers::none());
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
            "image preview did not open"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Preview, cx)));
}

#[gpui::test]
fn afterglow_right_pages_keep_their_native_routes_and_clear_styles_on_workspace_switch(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::WorkspaceView;
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));
    use_afterglow(&view, cx, true);
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.sidebar.clone());
    sidebar.update(cx, |s, cx| {
        s.open_url("https://example.invalid/".into(), cx)
    });
    cx.run_until_parked();
    draw(cx);
    let button = |key, cx: &mut VisualTestContext| {
        cx.debug_bounds(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .center()
    };
    assert!(button("context-browser-open-external", cx).x < button("context-browser-reload", cx).x);
    let target = button("context-browser-back", cx);
    cx.simulate_click(target, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Files, cx)));
    let target = button("inspector-tab-history", cx);
    cx.simulate_click(target, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("drawer-git-page").is_some());
    view.update(cx, |s, cx| {
        s.context.source_control.update(cx, |git, cx| {
            use crate::platform::git::{Change, Snapshot};
            git.receive_snapshot_for_test(
                Snapshot {
                    branch: "main".into(),
                    head: "demo".into(),
                    changes: vec![Change {
                        path: "draft.md".into(),
                        original: None,
                        index: ' ',
                        worktree: 'M',
                    }],
                    ..Default::default()
                },
                cx,
            );
            cx.notify();
        })
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("drawer-history-record").is_some());
    view.read_with(cx, |s, cx| {
        assert!(s.context.source_control.read(cx).drawer_skin.is_some())
    });
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.context.source_control.read(cx).drawer_skin.is_none())
    });
    assert!(cx.debug_bounds("drawer-git-page").is_none());
}
