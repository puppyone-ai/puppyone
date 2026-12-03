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
    assert!(cx.debug_bounds("ade-files-grid").is_some());
    assert!(cx.debug_bounds("ade-files-pathbar").is_some());
    assert!(cx.debug_bounds("ade-files-count").is_some());
    assert!(cx.debug_bounds("ade-files-item:dashboard").is_some());
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());

    // Toggle inline search filter bar on and off.
    let search_btn = cx.debug_bounds("ade-files-search-toggle").unwrap().center();
    cx.simulate_click(search_btn, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-search-bar").is_some());
    cx.simulate_click(search_btn, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-files-search-bar").is_none());

    // Switch to List view and verify preference persists.
    let list_btn = cx.debug_bounds("ade-files-view-list").unwrap().center();
    cx.simulate_click(list_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-list").is_some());
    assert!(cx.debug_bounds("ade-files-grid").is_none());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.prefs.store.read(cx).state.ade_files_view, AdeFilesView::List);
    });

    // Switch to Outline (Tree) view: reuses Explorer and hides item count.
    let tree_btn = cx.debug_bounds("ade-files-view-tree").unwrap().center();
    cx.simulate_click(tree_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-tree").is_some());
    assert!(cx.debug_bounds("ade-files-count").is_none());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.prefs.store.read(cx).state.ade_files_view, AdeFilesView::Tree);
    });

    // Switch back to Grid and drill into `dashboard/`.
    let grid_btn = cx.debug_bounds("ade-files-view-grid").unwrap().center();
    cx.simulate_click(grid_btn, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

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

    // Click toolbar Back `<` -> returns to workspace root.
    let nav_back = cx.debug_bounds("ade-files-nav-back").unwrap().center();
    cx.simulate_click(nav_back, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:README.md").is_some());
    assert!(cx.debug_bounds("ade-files-crumb:dashboard").is_none());

    // Click toolbar Forward `>` -> returns to `dashboard/`.
    let nav_fwd = cx.debug_bounds("ade-files-nav-forward").unwrap().center();
    cx.simulate_click(nav_fwd, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:dashboard/dashboard.html")
            .is_some()
    );
}
