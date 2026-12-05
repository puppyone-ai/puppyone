//! End-to-end GPUI tests for the unified ADE View `FilesBrowser` empty-folder
//! menu-row onboarding shared across Icons (`Grid`), `List`, and `Outline`
//! (`Tree`) views.
use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn ade_files_browser_empty_state_is_unified_across_icons_list_and_tree_and_creates_files(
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
            "{label}: local workspace omits Cloud Connect Agent row"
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

    // 4. Clicking Markdown creates `Untitled.md` immediately and opens it.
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
        if dir.path().join("Untitled.md").exists() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clicking Markdown in empty state failed to create Untitled.md"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(dir.path().join("Untitled.md").is_file());
}
