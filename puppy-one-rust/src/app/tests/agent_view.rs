//! Puppy Two Agent-first View integration tests: the left sidebar (This Mac,
//! its Spaces and loose chats), always-live main Agent canvas, and on-demand
//! right Inspector Drawer (Files / Preview / Changes).
use super::*;
use core::prelude::v1::test;

/// Starts a Shell window and switches it into Puppy Two's Agent outer shell so
/// all Agent-view integration tests exercise the unified Agent shell directly.
fn setup_agent_view(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup(cx);
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

#[gpui::test]
fn agent_view_mounts_agent_sidebar_main_workbench_and_closed_inspector(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "# Hello Puppy Two\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    view.update(cx, |s, cx| {
        assert!(
            s.panes.read(cx).explorer().open,
            "left Agent sidebar is open by default"
        );
        assert!(
            !s.panes.read(cx).right().open,
            "right Inspector Drawer starts closed by default"
        );
        let wb = s.agent.bench.read(cx);
        assert!(
            wb.content_visible(),
            "main-canvas Agent workbench stays live even while the right drawer is closed"
        );
        assert!(
            !wb.global_tabs(cx).is_empty(),
            "main-canvas Agent workbench opens an initial thread tab"
        );
    });
    assert!(
        cx.debug_bounds("agent-sidebar").is_some(),
        "left Agent sidebar is painted"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-machine").is_some(),
        "the sidebar is headed by this computer"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "the first new chat is not listed until its first message goes out"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-new-thread").is_some(),
        "Create New button is painted in left Agent sidebar"
    );
    assert!(
        cx.debug_bounds("header-files").is_none(),
        "minimal Header has no Files clutter"
    );
    assert!(
        cx.debug_bounds("header-changes").is_none(),
        "minimal Header has no Changes clutter"
    );
    assert!(
        cx.debug_bounds("header-sign-in").is_none(),
        "minimal Header has no Sign in clutter"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-home").is_none(),
        "minimal left sidebar has no bottom All projects / Settings footer"
    );
    assert!(
        cx.debug_bounds("launcher-shell").is_none(),
        "minimal main canvas has no bottom Terminal / Chat history / Scan footer"
    );
}

#[gpui::test]
fn inspector_drawer_toggles_files_preview_changes_and_auto_opens_on_file_open(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("hello.md");
    std::fs::write(&note, "# Hello\n\nAgent-first drive.\n").unwrap();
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
        if view.read_with(cx, |s, cx| s.workspace_root(cx).is_some()) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "folder failed to open");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Toggle Files drawer open and verify Row 1 places Computer first, then
    // Local computers show only Files in Row 1 (no Screen tab), with
    // History/Changes and Settings tucked under `...`.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    let header_bounds = cx
        .debug_bounds("inspector-drawer-header")
        .expect("inspector drawer header");
    let computer_bounds = cx
        .debug_bounds("inspector-computer-identity")
        .expect("v3 Design B leading computer identity");
    let files_bounds = cx
        .debug_bounds("inspector-tab-files")
        .expect("Files tab");
    assert!(
        cx.debug_bounds("inspector-tab-screen").is_none(),
        "local computers never display a Screen tab in the Right Sidebar"
    );
    let more_bounds = cx
        .debug_bounds("inspector-computer-more")
        .expect("Computer actions overflow button");
    assert!(
        files_bounds.origin.x > computer_bounds.origin.x
            && more_bounds.origin.x > files_bounds.origin.x,
        "Row 1 places Computer first, then Files, then overflow `...` on the right"
    );
    assert!(
        more_bounds.right() <= header_bounds.right(),
        "computer actions button fits inside header bounds"
    );
    assert!(
        cx.debug_bounds("inspector-tab-changes").is_none()
            && cx.debug_bounds("inspector-tab-settings").is_none()
            && cx.debug_bounds("inspector-tab-preview").is_none(),
        "History/Changes and Settings live inside the `...` overflow menu rather than crowding Row 1"
    );

    // Opening `...` reveals History/Changes and Settings; clicking Settings
    // opens the inline Computer Settings view with zero second toolbar row.
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("inspector-menu-history").is_some(),
        "History/Changes item appears inside `...` menu"
    );
    let settings_item = cx
        .debug_bounds("inspector-menu-settings")
        .expect("Settings item appears inside `...` menu");
    cx.simulate_click(settings_item.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::ComputerSettings, cx));
    });
    assert!(cx.debug_bounds("inspector-computer-settings").is_some());
    assert!(
        cx.debug_bounds("ade-files-toolbar").is_none(),
        "Row 2 files bar only appears inside Files"
    );

    // Clicking History/Changes inside `...` switches to local Changes.
    let more_bounds = cx.debug_bounds("inspector-computer-more").unwrap();
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    let history_item = cx
        .debug_bounds("inspector-menu-history")
        .expect("History/Changes item inside `...` menu");
    cx.simulate_click(history_item.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });

    // Attempting to open Screen on a local folder falls back cleanly to Files
    // on canvas ground while keeping AgentBench on the main canvas.
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |sb, cx| sb.open_screen(cx));
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        use crate::ui::appearance::ActiveAppearance as _;
        assert!(s.right_shows(Surface::Files, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), cx.palette().canvas);
    });
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());

    // Return to Files via the Files resource tab, then close.
    let files_tab = cx.debug_bounds("inspector-tab-files").unwrap().center();
    cx.simulate_click(files_tab, Modifiers::none());
    draw(cx);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    command(&view, cx, Command::ToggleFiles);
    view.update(cx, |s, cx| {
        assert!(!s.panes.read(cx).right().open);
    });

    // Opening a file via Explorer slides out the right drawer on nested Preview
    // inside Files, with a back-to-files breadcrumb bar.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("hello.md")), w, cx);
    });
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
            "nested file preview shows the Files breadcrumb return strip"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Preview, cx),
            "opening a file automatically slides out the right Preview inspector"
        );
    });
    let back = cx.debug_bounds("context-preview-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Files, cx),
            "clicking the preview back breadcrumb returns to the Files tree"
        );
    });

    // Re-open Preview, then switch to History and toggle closed.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("hello.md")), w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    command(&view, cx, Command::Changes);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });
    command(&view, cx, Command::Changes);
    view.update(cx, |s, cx| {
        assert!(!s.panes.read(cx).right().open);
    });

    // Opening a file referenced by an Agent (even with `:line` anchor) slides out Preview.
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::OpenAgentFile {
                root: dir.path().to_path_buf(),
                path: "hello.md:12".into(),
            },
            w,
            cx,
        );
    });
    cx.run_until_parked();
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Preview, cx),
            "clicking a file in an Agent transcript reveals it in the right Preview inspector"
        );
    });

    // Opening a web URL referenced by an Agent slides out the embedded Browser surface.
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::OpenAgentUrl(
                "http://localhost:3000/dashboard".into(),
            ),
            w,
            cx,
        );
    });
    cx.run_until_parked();
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Browser, cx),
            "clicking a web URL in an Agent transcript opens the Right Sidebar Browser preview"
        );
    });
}

#[gpui::test]
fn every_tab_is_a_sidebar_row_and_no_tab_strip_shows(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "# Hello\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    // The window starts on one new chat working in the home folder, not in
    // the project that opened.
    let home = crate::platform::paths::home_dir();
    let tabs = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)
    });
    assert_eq!(tabs.len(), 1, "{tabs:?}");
    assert!(tabs[0].launcher && tabs[0].root == home, "{tabs:?}");
    // Not sent yet, the new chat is the composer only: no row.
    let rows = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).rows_for_test());
    assert_eq!(rows, vec![]);
    let unsent = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| s.agent.sessions.read(cx).unsent_for_test())
    };
    assert_eq!(unsent(&view, cx), 1);

    // A tab the sidebar did not open joins the card shown, as a pane beside
    // the new chat; the global tabs never show a tab strip, only name bars.
    let group = tabs[0].group.expect("the new chat shows");
    view.update(cx, |s, cx| {
        let wb = s.agent.bench.clone();
        wb.update(cx, |wb, cx| {
            wb.new_launcher_tab(group, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
    let tabs_now = view.read_with(cx, |s, cx| s.agent.bench.read(cx).global_tabs(cx));
    assert_eq!(tabs_now.len(), 2, "{tabs_now:?}");
    assert!(tabs_now.iter().all(|t| t.group.is_some()), "both show: {tabs_now:?}");
    let rows = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).rows_for_test());
    assert_eq!(rows, vec![]);
    assert_eq!(unsent(&view, cx), 2);
    for tab in &tabs_now {
        let group = tab.group.unwrap();
        let header: &'static str = Box::leak(format!("workbench-header-{group}").into_boxed_str());
        let bar: &'static str = Box::leak(format!("workbench-pane-bar-{group}").into_boxed_str());
        assert!(cx.debug_bounds(header).is_none(), "no tab strip");
        assert!(cx.debug_bounds(bar).is_some(), "each pane has its name bar");
    }

    // A saved chat sleeps until clicked; showing it reopens it in a tab and
    // the untouched new chats left behind go.
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let saved = sidebar.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    draw(cx);
    assert!(!sidebar.read_with(cx, |s, _| s.is_open_for_test(&saved)));
    let row = cx.debug_bounds("agent-sidebar-row-0").expect("the saved chat's row");
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(sidebar.read_with(cx, |s, _| s.is_open_for_test(&saved)));
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows, vec![(None, "Weekly report".into(), false)], "{rows:?}");
    assert_eq!(unsent(&view, cx), 0);
    let tabs_left = view.read_with(cx, |s, cx| s.agent.bench.read(cx).global_tabs(cx));
    assert_eq!(tabs_left.len(), 1, "{tabs_left:?}");
}

/// A new chat stays off the list until it starts; then it is listed first,
/// above chats saved while it waited.
#[gpui::test]
fn a_new_chat_is_listed_once_it_starts(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    assert_eq!(sidebar.read_with(cx, |s, _| s.rows_for_test()), vec![]);
    assert_eq!(sidebar.read_with(cx, |s, _| s.unsent_for_test()), 1);

    // A chat saved meanwhile is listed; the new chat still is not.
    sidebar.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
    });
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows,
        vec![(None, "Weekly report".into(), false)],
        "{rows:?}"
    );

    // The new chat starts (its Agent in a terminal): it is listed, first.
    let tab = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)[0].clone()
    });
    assert!(tab.launcher, "{tab:?}");
    view.update_in(cx, |s, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, true, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        let wb = s.agent.bench.clone();
        wb.update(cx, |wb, cx| {
            wb.place(tab.group.unwrap(), Some(tab.tab), std::rc::Rc::new(item), cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(!rows[0].2 && rows[0].1 != "Weekly report", "{rows:?}");
    assert_eq!(rows[1].1, "Weekly report", "{rows:?}");
    assert_eq!(sidebar.read_with(cx, |s, _| s.unsent_for_test()), 0);
}

#[gpui::test]
fn chats_file_into_spaces_come_out_and_archive_by_choice(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);

    // New chat twice: the one not sent yet is shown again, not doubled, and
    // neither is listed.
    command(&view, cx, Command::NewThread);
    command(&view, cx, Command::NewThread);
    cx.run_until_parked();
    let (listed, unsent) = view.read_with(cx, |s, cx| {
        let sidebar = s.agent.sessions.read(cx);
        (sidebar.rows_for_test().len(), sidebar.unsent_for_test())
    });
    assert_eq!((listed, unsent), (0, 1));

    // Two saved chats that sleep; one goes into a Space and comes back out.
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let (work, report) = sidebar.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        let report = s.add_saved_session_for_test("Fix login", Some(PathBuf::from("/tmp")));
        cx.notify();
        (work, report)
    });
    sidebar.update(cx, |s, cx| s.move_for_test(&report, Some(work.clone()), cx));
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows[0],
        (Some("Work".into()), "Fix login".into(), false),
        "{rows:?}"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-heading-chats").is_some(),
        "with a Space, the loose chats have their heading"
    );
    sidebar.update(cx, |s, cx| s.move_for_test(&report, None, cx));
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert!(rows.iter().all(|(space, _, _)| space.is_none()), "{rows:?}");

    // Deleting a sleeping chat removes it directly (no Archived drawer).
    sidebar.update(cx, |s, cx| s.remove_for_test(&report, cx));
    draw(cx);
    assert!(
        sidebar
            .read_with(cx, |s, _| s.card_for_test("Fix login"))
            .is_none()
    );
    assert!(cx.debug_bounds("agent-sidebar-archived").is_none());

    // Deleting a Space removes its chats along with it.
    let weekly = sidebar
        .read_with(cx, |s, _| s.card_for_test("Weekly report"))
        .unwrap();
    sidebar.update(cx, |s, cx| {
        s.move_for_test(&weekly, Some(work.clone()), cx);
        s.remove_space_for_test(&work, cx);
    });
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert!(
        rows.iter().all(|(_, title, _)| title != "Weekly report"),
        "{rows:?}"
    );
    assert!(cx.debug_bounds("agent-sidebar-archived").is_none());
}

/// Resizing the Shell window must update the main-canvas launcher composer
/// width and centering on the exact same draw frame (zero lag / zero drift).
#[gpui::test]
fn main_canvas_launcher_composer_tracks_window_resize_in_one_frame(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# Puppy Two\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    for window_w in [1280f32, 900., 780., 1040., 720., 1360.] {
        cx.update(|w, cx| {
            w.resize(size(px(window_w), px(800.)));
            w.bounds_changed(cx);
            w.draw(cx).clear(cx);
        });
        let editor = view.read_with(cx, |s, _| s.frame.layout.editor);
        let stage = cx
            .debug_bounds("launcher-stage")
            .expect("launcher stage painted");
        let expected_w =
            (editor.w - 48.).clamp(0., crate::app::agent_bench::HERO_COLUMN_MAX);
        assert!(
            (f32::from(stage.size.width) - expected_w).abs() < 1.0,
            "at window width {window_w} (editor.w = {}), launcher stage width {} drifted from {expected_w}",
            editor.w,
            f32::from(stage.size.width),
        );
        let stage_center = f32::from(stage.center().x);
        let editor_center = editor.x + editor.w * 0.5;
        assert!(
            (stage_center - editor_center).abs() < 1.0,
            "at window width {window_w}, launcher stage center {stage_center} drifted from editor center {editor_center}",
        );
    }
}

#[gpui::test]
fn right_sidebar_toggle_button_expands_and_collapses_from_same_top_right_spot(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "# Hello\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    let right_open =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.panes.read(cx).right().open);
    let header = px(crate::theme::HEADER);
    let expected_right = px(1280. - crate::theme::metric::TITLEBAR_CONTENT_END);

    // Default headerless mode: right sidebar starts closed, with a top-right
    // local computer toggle pinned flush with the trailing titlebar inset.
    assert!(!right_open(cx));
    assert!(
        cx.debug_bounds("toggle-right-sidebar-local").is_some(),
        "local workspace uses the local computer emblem on the top-right toggle"
    );
    let closed_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("closed right sidebar shows top-right expand toggle");
    assert!(
        closed_toggle.bottom() <= header,
        "toggle sits inside the top 40px bar: {closed_toggle:?}"
    );
    assert!(
        (closed_toggle.right() - expected_right).abs() <= px(1.0),
        "toggle hugs the right edge: got {:?}, expected {expected_right:?}",
        closed_toggle.right()
    );

    // Clicking near the right edge of the button must expand the right sidebar
    // rather than being intercepted by the collapsed edge resize lane.
    let near_right_edge = point(closed_toggle.right() - px(2.), closed_toggle.center().y);
    cx.simulate_click(near_right_edge, Modifiers::none());
    draw(cx);
    assert!(right_open(cx), "clicking toggle-right-sidebar expands right sidebar");
    assert!(cx.debug_bounds("inspector-drawer-header").is_some());

    // Open in headerless mode: the quiet `panel-right` drawer toggle stays in
    // the top-right corner of the main chat column (outside the right drawer)
    // so the right drawer header stays focused solely on Computer + Files/Screen.
    let open_header = cx
        .debug_bounds("inspector-drawer-header")
        .expect("open right sidebar renders inspector header");
    let open_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("open right sidebar keeps drawer toggle in main chat top-right");
    assert!(
        open_toggle.right() <= open_header.origin.x + px(1.0)
            && (open_toggle.origin.y - closed_toggle.origin.y).abs() <= px(1.0),
        "toggle lives at the main chat top-right edge outside the drawer: toggle={open_toggle:?}, drawer_header={open_header:?}"
    );
    let files_tab_bounds = cx
        .debug_bounds("inspector-tab-files")
        .expect("Files tab renders inside open inspector header");
    assert!(
        cx.debug_bounds("inspector-tab-screen").is_none(),
        "local computer header omits Screen tab"
    );
    let more_btn_bounds = cx
        .debug_bounds("inspector-computer-more")
        .expect("Overflow menu button renders inside open inspector header");
    let compact = px(crate::theme::control_compact());
    let left_row = px(crate::theme::control());
    assert!(
        compact < left_row,
        "right inspector header controls stay one size smaller than left sidebar rows"
    );
    for (name, bounds) in [
        ("toggle-right-sidebar", open_toggle),
        ("inspector-tab-files", files_tab_bounds),
        ("inspector-computer-more", more_btn_bounds),
    ] {
        assert!(
            (bounds.size.height - compact).abs() <= px(0.5),
            "{name} height must match compact inspector bar height {compact:?}: got {:?}",
            bounds.size.height
        );
    }

    cx.simulate_click(open_toggle.center(), Modifiers::none());
    draw(cx);
    assert!(
        !right_open(cx),
        "clicking toggle-right-sidebar while open collapses right sidebar"
    );
    assert!(cx.debug_bounds("inspector-drawer-header").is_none());

    // Normal Header mode (`hidden_header == false`): the Header itself holds
    // the top-right toggle (mirroring the left panel-left button) and toggles
    // cleanly without duplicating a second toggle inside the drawer header.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.experimental.hidden_header = false, cx)
        });
    });
    draw(cx);
    let header_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("normal Header mode renders top-right toggle");
    assert!(header_toggle.bottom() <= header);
    assert!((header_toggle.right() - expected_right).abs() <= px(1.0));

    cx.simulate_click(header_toggle.center(), Modifiers::none());
    draw(cx);
    assert!(right_open(cx));
    let drawer_header = cx
        .debug_bounds("inspector-drawer-header")
        .expect("inspector header painted below Header");
    assert!(
        drawer_header.origin.y >= header,
        "inspector header sits below the full-width Header: {drawer_header:?}"
    );
    let header_toggle_open = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("Header keeps the single top-right toggle while open");
    assert!(
        header_toggle_open.bottom() <= header,
        "toggle stays in the Header without duplicating in the drawer header: {header_toggle_open:?}"
    );

    cx.simulate_click(header_toggle_open.center(), Modifiers::none());
    draw(cx);
    assert!(!right_open(cx));

    // A fresh ADE View window starts on Files even when preferences store
    // Changes from IDE View.
    view.update_in(cx, |s, w, cx| {
        let preferences = s.prefs.store.clone();
        preferences.update(cx, |store, cx| {
            store.change(
                |p| {
                    p.workspace_view = crate::features::settings::WorkspaceView::Agent;
                    p.right_sidebar_surface =
                        crate::features::settings::RightSidebarSurface::Changes;
                },
                cx,
            )
        });
        let panes = cx.new(|cx| crate::app::panes::PaneLayout::new(false, w, cx));
        let context = crate::app::context::ContextTools::new(w, cx);
        let handles = context.handles(
            s.explorer.view.clone(),
            s.editor.clone(),
            s.session.docs.clone(),
            s.cloud.read(cx).screen.clone(),
        );
        let sidebar = cx.new(|cx| {
            crate::app::right_sidebar::RightSidebar::new(
                Surface::Agent,
                preferences,
                panes,
                s.agent.bench.clone(),
                handles,
                cx,
            )
        });
        sidebar.read_with(cx, |sb, _| {
            assert!(
                sb.is(Surface::Files),
                "fresh ADE View right sidebar defaults to Files despite stored Changes preference"
            );
        });
    });

    // Opening Changes in ADE View, collapsing, and expanding defaults back to Files.
    command(&view, cx, Command::Changes);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert!(!right_open(cx));
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Files, cx),
            "expanding the ADE View right sidebar defaults to Files, not Changes"
        );
    });
}

#[gpui::test]
fn right_sidebar_header_ground_matches_active_surface_and_skips_double_inset(
    cx: &mut TestAppContext,
) {
    use crate::ui::appearance::ActiveAppearance as _;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("guide.md");
    std::fs::write(&note, "# Guide\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    // Embedded Preview editor sits under inspector-drawer-header, so it must
    // not stack an extra floating-header chrome inset on top of it.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.editor.read(cx).chrome_inset(cx), 0.);
    });

    // Files surface shares the editor canvas ground in ADE View.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Files, cx));
        assert_eq!(t.auxiliary(), t.canvas);
        assert_ne!(t.sidebar, t.canvas);
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.canvas);
        assert_eq!(s.explorer.view.read(cx).painted_ground(cx), t.canvas);
    });

    // ADE View keeps the left sidebar's 0.5px hairline divider while widening
    // the right Context Drawer's border to 1px against the shared canvas ground.
    let left_divider = cx
        .debug_bounds("left-sash-divider")
        .expect("left sidebar divider");
    let right_divider = cx
        .debug_bounds("right-sash-divider")
        .expect("right sidebar divider");
    assert_eq!(
        f32::from(left_divider.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
    assert_eq!(
        f32::from(right_divider.size.width),
        crate::theme::metric::PEER_DIVIDER_WIDTH
    );

    // Preview surface also uses canvas ground.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(note.clone()), w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Preview, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.canvas);
    });

    // Changes surface shares the editor canvas ground matching SourceControl.
    command(&view, cx, Command::Changes);
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Git, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.canvas);
    });

    // Switching back to IDE View restores the shaded right auxiliary sidebar
    // ground and its 0.5px hairline border.
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Files),
    );
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert_eq!(t.auxiliary(), t.sidebar);
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.sidebar);
        assert_eq!(s.explorer.view.read(cx).painted_ground(cx), t.sidebar);
    });
    let ide_left = cx
        .debug_bounds("left-sash-divider")
        .expect("IDE left sidebar divider");
    let ide_right = cx
        .debug_bounds("right-sash-divider")
        .expect("IDE right sidebar divider");
    assert_eq!(
        f32::from(ide_left.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
    assert_eq!(
        f32::from(ide_right.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
}

/// Cards team up: one dropped on a pane's edge brings its chat in there,
/// panes rearrange on any edge (beside or above and below one another), and
/// a pane closed gets a card of its own again (its chat keeps running,
/// unseen).
/// A computer is the list's outer group, set as a heading over its cards:
/// shorter than a card, above them, and clicking it folds them away and
/// brings them back.
#[gpui::test]
fn a_computer_is_a_heading_over_its_cards(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sidebar.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac's heading");
    let card = cx.debug_bounds("agent-sidebar-row-0").expect("the card");
    assert!(
        heading.bottom() <= card.top(),
        "the computer heads its cards"
    );
    assert!(
        heading.size.height < card.size.height,
        "a heading, not a row: {heading:?} vs {card:?}"
    );

    cx.simulate_click(heading.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "folded, its cards go"
    );
    let heading = cx.debug_bounds("agent-sidebar-machine").unwrap();
    cx.simulate_click(heading.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
}

/// A Space folds to its heading, which then counts its cards; the fold is
/// the user's arrangement and is kept with it.
#[gpui::test]
fn a_space_folds_to_its_heading(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let work = sessions.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        work
    });
    for title in ["Weekly report", "Fix login"] {
        let card = sessions
            .read_with(cx, |s, _| s.card_for_test(title))
            .unwrap();
        sessions.update(cx, |s, cx| s.move_for_test(&card, Some(work.clone()), cx));
    }
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());

    let heading = Box::leak(format!("agent-sidebar-heading-{work}").into_boxed_str());
    let at = cx.debug_bounds(heading).expect("the Space's heading");
    cx.simulate_click(at.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "folded, its cards go"
    );
    assert!(sessions.read_with(cx, |s, _| s.library().space(&work).unwrap().folded));

    let at = cx.debug_bounds(heading).unwrap();
    cx.simulate_click(at.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());
    assert!(!sessions.read_with(cx, |s, _| s.library().space(&work).unwrap().folded));
}

/// ⌘K puts the keys in the sidebar's search: the list keeps the cards it
/// finds, says so when it finds none, Enter shows the first one found and
/// Escape brings the whole list back.
#[gpui::test]
fn the_search_keeps_the_cards_it_finds(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "sidebar keeps no resting search bar until ⌘K is pressed"
    );

    command(&view, cx, Command::SearchSessions);
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-search").is_some());
    cx.simulate_input("LOGIN");
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-row-1").is_none(),
        "only the card found stays"
    );

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let fix = sessions.read_with(cx, |s, _| s.card_for_test("Fix login"));
    assert_eq!(sessions.read_with(cx, |s, _| s.shown_for_test()), fix);

    // The card took the keys; ⌘K gives them back to the search.
    command(&view, cx, Command::SearchSessions);
    cx.simulate_input("zzz");
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-no-matches").is_some());
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_none());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-1").is_some(),
        "the whole list again"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "Escape dismisses the sidebar search bar"
    );
}

/// Scrolled past, a computer's heading stays at the top of the list while
/// its cards still show.
#[gpui::test]
fn a_scrolled_computers_heading_stays_on_top(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(420.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        for n in 0..24 {
            s.add_saved_session_for_test(&format!("Chat {n}"), None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-pinned").is_none());
    let first = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: first.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
        ..Default::default()
    });
    draw(cx);
    draw(cx);
    let pinned = cx
        .debug_bounds("agent-sidebar-pinned")
        .expect("This Mac's heading stays on top");
    let sidebar = cx.debug_bounds("agent-sidebar").unwrap();
    assert!(
        (pinned.top() - sidebar.top()).abs() < px(8.),
        "pinned at the top of the sidebar list: {pinned:?} vs {sidebar:?}"
    );
}

#[gpui::test]
fn cards_team_up_rearrange_and_take_out(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{Axis, Edge, PaneTree, AgentBenchEvent};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let (fix, weekly) = sidebar.update(cx, |s, cx| {
        let weekly = s.add_saved_session_for_test("Weekly report", None);
        let fix = s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        (fix, weekly)
    });
    sidebar.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(sidebar.read_with(cx, |s, _| s.shown_for_test()), Some(fix.clone()));
    let fix_tab = sidebar.read_with(cx, |s, _| s.tabs_for_test(&fix))[0];

    // Weekly report's card dropped on the right edge of Fix login's pane.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: weekly.clone(),
            target: fix_tab,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![(None, vec!["Fix login".to_owned(), "Weekly report".to_owned()])],
        "{cards:?}"
    );
    let tabs = sidebar.read_with(cx, |s, _| s.tabs_for_test(&fix));
    assert_eq!(tabs.len(), 2);
    let shown = |cx: &mut VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.global_tabs(cx)
                .into_iter()
                .filter(|t| t.group.is_some())
                .map(|t| t.tab)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(shown(cx).len(), 2, "both chats show side by side");

    // Weekly report's pane moves to the left of Fix login's.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::PaneDropped {
            tab: tabs[1],
            target: tabs[0],
            edge: Edge::Left,
        })
    });
    cx.run_until_parked();
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(cards[0].1, ["Weekly report", "Fix login"], "{cards:?}");

    // Fix login's pane goes under Weekly report's: one above the other.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::PaneDropped {
            tab: tabs[0],
            target: tabs[1],
            edge: Edge::Bottom,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Vertical,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(tabs[1])),
            second: Box::new(PaneTree::Pane(tabs[0])),
        })),
        "{panes:?}"
    );
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(cards[0].1, ["Weekly report", "Fix login"], "{cards:?}");

    // Closed, Weekly report is a card of its own right after the one it
    // left, which shows Fix login alone; its tab keeps running unseen.
    workbench.update(cx, |_, cx| cx.emit(AgentBenchEvent::Close(tabs[1])));
    cx.run_until_parked();
    draw(cx);
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Fix login".to_owned()]),
            (None, vec!["Weekly report".to_owned()]),
        ],
        "{cards:?}"
    );
    assert_eq!(shown(cx), vec![tabs[0]]);
    let all = workbench.read_with(cx, |w, cx| w.global_tabs(cx).len());
    assert_eq!(all, 2, "the chat closed keeps its tab");
}

/// Apple-style restrained, borderless sidebar drag interactions:
/// 1. Dragging a chat header's grip (`workbench-pane-grip-{group}`) onto the
///    center of another sidebar card dwells -> double-pulses (borderless) ->
///    **spring-loads** (switches the main canvas to that card while keeping the
///    drag active), letting the user glide onto the canvas and drop the chat on
///    an exact split edge (Left/Right/Top/Bottom).
/// 2. Dragging a chat header between sidebar cards smoothly slides cards apart
///    (zero blue lines / zero borders) to extract a session as its own
///    standalone card at that exact slot.
/// 3. Dragging a sidebar card (`CardDrag`) vacates its slot and smoothly slides
///    siblings like Apple Home Screen icons to rearrange live before drop.
#[gpui::test]
fn pane_header_grip_drags_into_sidebar_to_combine_or_split_between_cards(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let agent_sidebar = view.read_with(cx, |s, _| s.agent.sidebar.clone());
    let (alpha, beta, gamma) = sessions.update(cx, |s, cx| {
        let gamma = s.add_saved_session_for_test("Gamma", None);
        let beta = s.add_saved_session_for_test("Beta", None);
        let alpha = s.add_saved_session_for_test("Alpha", None);
        cx.notify();
        (alpha, beta, gamma)
    });
    // Initial sidebar order: `[Alpha, Beta, Gamma]`. Show `Alpha`.
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&alpha, w, cx));
    cx.run_until_parked();
    draw(cx);

    let dyn_bounds = |cx: &mut VisualTestContext, sel: String| {
        cx.debug_bounds(Box::leak(sel.into_boxed_str()))
    };

    let grip_of = |cx: &mut VisualTestContext, tab_id: crate::features::agent_bench::Id| {
        let group = workbench
            .read_with(cx, |w, cx| w.global_tabs(cx))
            .into_iter()
            .find(|t| t.tab == tab_id)
            .and_then(|t| t.group)
            .expect("tab must be visible in a pane group");
        let sel = format!("workbench-pane-grip-{group}");
        dyn_bounds(cx, sel.clone())
            .unwrap_or_else(|| panic!("missing grip selector {sel}"))
            .center()
    };

    let drag_to = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            from + point(px(-16.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };

    // 1. SPRING-LOAD FLOW: drag `Alpha`'s header grip onto `Beta`'s center
    //    -> dwell fires spring-load -> main canvas switches to `Beta` while the
    //    drag stays active -> glide right onto `Beta`'s pane on the main canvas
    //    and drop on its RIGHT edge -> `[Beta, Alpha]` side by side!
    let alpha_tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&alpha))[0];
    let alpha_grip = grip_of(cx, alpha_tab);
    let beta_row = cx.debug_bounds("agent-sidebar-row-1").unwrap();
    let beta_mid = beta_row.center();
    drag_to(cx, alpha_grip, beta_mid);
    assert!(
        dyn_bounds(cx, format!("agent-sidebar-spring-{beta}")).is_some(),
        "hovering a card's center activates quiet borderless spring-load state"
    );
    assert_eq!(
        agent_sidebar.read_with(cx, |sb, _| sb.spring_target()),
        Some((beta.clone(), false)),
        "spring-load begins in pre-fire dwell state"
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(alpha.clone()),
        "canvas stays on Alpha until spring-load dwell completes"
    );

    // Advance virtual clock past spring-load dwell (~510ms): canvas switches to Beta!
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        agent_sidebar.read_with(cx, |sb, _| sb.spring_target()),
        Some((beta.clone(), true)),
        "spring-load marks Beta as fired after dwell"
    );
    assert!(
        cx.update(|_, cx| cx.has_active_drag()),
        "spring-loading into Beta must keep the active drag held"
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(beta.clone()),
        "spring-load switches the main canvas to Beta automatically"
    );

    // Now glide the still-held `Alpha` pane over onto `Beta`'s pane on the main
    // canvas (right edge) and drop it there!
    let beta_group = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.group.is_some())
        .and_then(|t| t.group)
        .expect("Beta is shown on main canvas after spring-load");
    let beta_pane = dyn_bounds(cx, format!("workbench-group-content-{beta_group}")).unwrap();
    let beta_right = point(
        beta_pane.origin.x + beta_pane.size.width - px(24.),
        beta_pane.center().y,
    );
    cx.simulate_mouse_move(beta_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    cx.simulate_mouse_up(beta_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Beta".to_owned(), "Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
        ],
        "dropping spring-loaded Alpha onto Beta's right canvas edge combines [Beta, Alpha]: {cards:?}"
    );
    let combined_tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&beta));
    assert_eq!(combined_tabs.len(), 2);

    // 2. SLIDE-APART EXTRACT BETWEEN CARDS: drag `Alpha` OUT of `[Beta, Alpha]`
    //    to the top edge of `Gamma` (row 1) -> `Gamma` slides down by +stride
    //    opening a clean slot (no blue lines, no borders) -> drop extracts `Alpha`
    //    as its own standalone card BETWEEN `Beta` and `Gamma`: `[Beta, Alpha, Gamma]`.
    let alpha_in_split_grip = grip_of(cx, combined_tabs[1]);
    let gamma_row = cx.debug_bounds("agent-sidebar-row-1").unwrap();
    let gamma_top = point(gamma_row.center().x, gamma_row.origin.y + px(2.));
    drag_to(cx, alpha_in_split_grip, gamma_top);
    let gamma_offset = agent_sidebar.read_with(cx, |sb, _| {
        sb.drag_row_offset(&format!("card:{gamma}"))
    });
    assert!(
        (gamma_offset - crate::theme::sidebar_stride()).abs() < 0.5,
        "Gamma should slide down by one full row stride to open the slot, got {gamma_offset}"
    );
    cx.simulate_mouse_up(gamma_top, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Beta".to_owned()]),
            (None, vec!["Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
        ],
        "dropping Alpha in the opened slot extracts Alpha between Beta and Gamma: {cards:?}"
    );
    let shown_panes = workbench.read_with(cx, |w, cx| {
        w.global_tabs(cx)
            .into_iter()
            .filter(|t| t.group.is_some())
            .count()
    });
    assert_eq!(shown_panes, 1, "Beta stays cleanly open with 1 pane");

    // 3. LIVE APPLE-STYLE CARD REORDER (`CardDrag`): drag `Beta` (row 0) down
    //    onto `Gamma`'s slot (row 2) -> both `Alpha` and `Gamma` slide UP by
    //    -stride opening slot 2 at the bottom -> drop commits `[Alpha, Gamma, Beta]`.
    let beta_row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    let gamma_row = cx.debug_bounds("agent-sidebar-row-2").unwrap();
    drag_to(cx, beta_row.center(), gamma_row.center());
    let gamma_slide = agent_sidebar.read_with(cx, |sb, _| {
        sb.drag_row_offset(&format!("card:{gamma}"))
    });
    assert!(
        (gamma_slide + crate::theme::sidebar_stride()).abs() < 0.5,
        "dragging Beta down onto Gamma's slot should slide Gamma up by -stride, got {gamma_slide}"
    );
    cx.simulate_mouse_up(gamma_row.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
            (None, vec!["Beta".to_owned()]),
        ],
        "CardDrag rearranges live to the bottom slot: {cards:?}"
    );
}

/// A terminal is a process: its pane's close button ends it (a shell at its
/// prompt is idle, so nothing is asked) and it leaves its card for good.
#[gpui::test]
fn a_terminal_closes_from_its_pane_and_leaves_its_card(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let tab = workbench.read_with(cx, |w, cx| w.global_tabs(cx)[0].clone());
    view.update_in(cx, |_, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, false, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        workbench.update(cx, |wb, cx| {
            wb.place(tab.group.unwrap(), Some(tab.tab), std::rc::Rc::new(item), cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows.len(), 1, "the terminal is listed: {rows:?}");
    // Hovered, a terminal's name bar offers to close it.
    let group = tab.group.unwrap();
    let name: &'static str =
        Box::leak(format!("workbench-pane-name-{group}").into_boxed_str());
    let close: &'static str =
        Box::leak(format!("workbench-pane-close-{group}").into_boxed_str());
    let at = cx.debug_bounds(name).expect("the pane's name bar").center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    let close = cx
        .debug_bounds(close)
        .expect("a terminal pane offers to close");
    cx.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows, vec![], "the closed terminal left its card");
    let tabs = workbench.read_with(cx, |w, cx| w.global_tabs(cx));
    assert!(tabs.iter().all(|t| t.tab != tab.tab), "{tabs:?}");
}

/// With the pointer anywhere in a pane, its bar offers, right to left, to
/// close it, a new chat under it and a new chat beside it. Closed, a new
/// chat never sent goes, and a conversation alone gives the window back to
/// a new chat while it stays listed; a new chat alone has nothing to close.
#[gpui::test]
fn a_pane_splits_and_closes_from_its_bar(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{AgentBenchEvent, Axis, Edge, PaneTree};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(900.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    let weekly = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let group_of = |cx: &mut VisualTestContext, tab| {
        workbench
            .read_with(cx, |w, cx| w.global_tabs(cx))
            .into_iter()
            .find(|t| t.tab == tab)
            .and_then(|t| t.group)
            .expect("the tab shows")
    };
    let selector = |name: &str, group| -> &'static str {
        Box::leak(format!("workbench-{name}-{group}").into_boxed_str())
    };
    let group = group_of(cx, weekly);
    let content = cx
        .debug_bounds(selector("group-content", group))
        .expect("the chat");
    cx.simulate_mouse_move(content.center(), None, Modifiers::none());
    draw(cx);
    let button = |cx: &mut VisualTestContext, name: &str| {
        cx.debug_bounds(selector(&format!("pane-{name}"), group))
            .unwrap_or_else(|| panic!("the pane offers {name}"))
    };
    let (right, down, close) = (
        button(cx, "split-right"),
        button(cx, "split-down"),
        button(cx, "close"),
    );
    assert!(
        right.origin.x < down.origin.x && down.origin.x < close.origin.x,
        "right to left: close, split down, split right"
    );

    // Split right: a new chat beside it.
    cx.simulate_click(right.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(tabs.len(), 2, "{tabs:?}");
    let beside = *tabs.iter().find(|t| **t != weekly).unwrap();
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(weekly)),
            second: Box::new(PaneTree::Pane(beside)),
        })),
        "{panes:?}"
    );

    // Split down, on the new chat: one under it.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::Split {
            tab: beside,
            edge: Edge::Bottom,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    let under = *tabs
        .iter()
        .find(|t| **t != weekly && **t != beside)
        .expect("a third pane");
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(weekly)),
            second: Box::new(PaneTree::Split {
                axis: Axis::Vertical,
                ratio: 0.5,
                first: Box::new(PaneTree::Pane(beside)),
                second: Box::new(PaneTree::Pane(under)),
            }),
        })),
        "{panes:?}"
    );

    // The new chats never sent go when closed.
    for tab in [under, beside] {
        workbench.update(cx, |_, cx| cx.emit(AgentBenchEvent::Close(tab)));
        cx.run_until_parked();
    }
    draw(cx);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.tabs_for_test(&card)),
        [weekly]
    );
    assert_eq!(sessions.read_with(cx, |s, _| s.unsent_for_test()), 0);

    // Alone, the conversation closed makes way for a new chat; it stays
    // listed, its tab running unseen.
    workbench.update(cx, |_, cx| cx.emit(AgentBenchEvent::Close(weekly)));
    cx.run_until_parked();
    draw(cx);
    let rows = sessions.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows,
        vec![(None, "Weekly report".into(), false)],
        "{rows:?}"
    );
    assert_ne!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card.clone())
    );
    assert_eq!(sessions.read_with(cx, |s, _| s.unsent_for_test()), 1);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.tabs_for_test(&card)),
        [weekly]
    );
    let new = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.group.is_some())
        .expect("the new chat shows");
    let group = new.group.unwrap();
    let content = cx
        .debug_bounds(selector("group-content", group))
        .expect("the new chat");
    cx.simulate_mouse_move(content.center(), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds(selector("pane-split-right", group)).is_none(),
        "a standalone unsent new chat carries no split chrome in its header"
    );
    assert!(
        cx.debug_bounds(selector("pane-split-down", group)).is_none(),
        "a standalone unsent new chat carries no split chrome in its header"
    );
    assert!(
        cx.debug_bounds(selector("pane-close", group)).is_none(),
        "a new chat alone has nothing to close"
    );
    let switch = cx
        .debug_bounds("launcher-switch-terminal")
        .expect("Switch to terminal sits in the bottom-right corner of an unsent new chat");
    assert!(
        switch.center().y > content.center().y && switch.center().x > content.center().x,
        "Switch to terminal sits in the bottom-right corner, leaving the top-right bar clean: switch={switch:?} content={content:?}"
    );
}

/// When a tab goes, its session's kind says what that means: a chat that
/// ran sleeps (still listed, reopened when its card shows again), while a
/// terminal goes with its tab.
#[gpui::test]
fn a_closed_chat_tab_sleeps_and_its_card_reopens_it(cx: &mut TestAppContext) {
    use crate::app::sessions::{AgentState, State};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    assert_eq!(sessions.read_with(cx, |s, _| s.states_for_test(&card)), vec![None]);
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert!(sessions.read_with(cx, |s, _| s.is_open_for_test(&card)));
    let state = sessions.read_with(cx, |s, _| s.states_for_test(&card))[0];
    assert!(
        matches!(
            state,
            Some(State::Agent(AgentState::Idle | AgentState::Failed))
        ),
        "{state:?}"
    );

    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    workbench.update(cx, |w, cx| w.close_tab(tab, cx));
    cx.run_until_parked();
    draw(cx);
    let rows = sessions.read_with(cx, |s, _| s.rows_for_test());
    assert!(rows.iter().any(|r| r.1 == "Weekly report"), "it sleeps, still listed: {rows:?}");
    assert!(!sessions.read_with(cx, |s, _| s.is_open_for_test(&card)));
    assert_eq!(sessions.read_with(cx, |s, _| s.states_for_test(&card)), vec![None]);

    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    assert!(sessions.read_with(cx, |s, _| s.is_open_for_test(&card)), "shown, it reopens");
}

/// Only the grip on a pane's mark picks the pane up: the mark turns into it
/// on hover. A press on the pane's name, the window's title bar, never
/// does, so moving the window never moves a pane.
#[gpui::test]
fn only_the_grip_on_its_mark_picks_a_pane_up(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let group = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.tab == tab)
        .and_then(|t| t.group)
        .expect("the chat shows");
    let selector = |name: &str| -> &'static str {
        Box::leak(format!("workbench-pane-{name}-{group}").into_boxed_str())
    };
    let drag = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            at + point(px(60.), px(40.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        let dragging = cx.update(|_, cx| cx.has_active_drag());
        cx.simulate_mouse_up(
            at + point(px(60.), px(40.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.run_until_parked();
        draw(cx);
        dragging
    };
    let moves = || crate::features::agent_bench::WINDOW_MOVES.with(|n| n.get());
    let before = moves();
    let name = cx
        .debug_bounds(selector("name"))
        .expect("the pane's name")
        .center();
    assert!(
        !drag(cx, name),
        "the name is the window's title bar, not a handle"
    );
    assert_eq!(moves(), before + 1, "a press on the name moves the window");
    let grip = cx
        .debug_bounds(selector("grip"))
        .expect("the pane's grip")
        .center();
    assert!(drag(cx, grip), "the grip picks the pane up");
}

/// A divider the user lets go of keeps its place: the card's layout takes
/// the new sizes, and they show again when the card comes back.
#[gpui::test]
fn a_card_keeps_the_sizes_its_dividers_were_dragged_to(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{Axis, Edge, PaneTree, AgentBenchEvent};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let (fix, weekly, other) = sessions.update(cx, |s, cx| {
        let other = s.add_saved_session_for_test("Other", None);
        let weekly = s.add_saved_session_for_test("Weekly report", None);
        let fix = s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        (fix, weekly, other)
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    let fix_tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&fix))[0];
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: weekly.clone(),
            target: fix_tab,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&fix));
    // The user drags the divider to 70% and lets go.
    let dragged = PaneTree::Split {
        axis: Axis::Horizontal,
        ratio: 0.7,
        first: Box::new(PaneTree::Pane(tabs[0])),
        second: Box::new(PaneTree::Pane(tabs[1])),
    };
    workbench.update(cx, |w, cx| {
        w.show_panes(Some(&dragged), Some(tabs[0]), cx);
        cx.emit(AgentBenchEvent::GlobalPanesResized);
    });
    cx.run_until_parked();
    // Away to another card and back: the sizes are the card's.
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&other, w, cx));
    cx.run_until_parked();
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&dragged)),
        "{panes:?}"
    );
}

/// Switching between the IDE View's `Files` outer shell and the ADE View's
/// `Agent` outer shell via Settings → Experimental Features → View swaps
/// left/main/right outer shells and theme stage live without putting any
/// switcher in the Header, while keeping all underlying kernel entities alive.
#[gpui::test]
fn switching_between_files_and_agent_views_swaps_outer_shells_while_preserving_kernels(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::{Page, WorkspaceView};
    use crate::ui::appearance::ActiveAppearance as _;

    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));

    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("README.md");
    std::fs::write(&note, "# Unified PuppyOne\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "workspace opened", &|s, cx| {
        s.workspace_root(cx).is_some()
    });
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFile("README.md".into())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "document opened", &|s, cx| {
        s.files(cx).opened().is_some()
    });
    draw(cx);

    // 1. Default startup is Puppy One's Files outer shell, with NO view switcher in Header.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Files);
        let t = cx.palette();
        assert_eq!(t.agent(), t.auxiliary());
        assert!(!s.agent.bench.read(cx).is_global_tabs());
    });
    assert!(cx.debug_bounds("agent-sidebar").is_none());
    assert!(cx.debug_bounds("workspace-view-switcher").is_none());
    assert!(cx.debug_bounds("header-changes").is_some());

    // Capture live entity IDs to prove kernels are shared and never recreated.
    let (wb_id, explorer_id, editor_id, docs_id) = view.read_with(cx, |s, _| {
        (
            s.agent.bench.entity_id(),
            s.explorer.view.entity_id(),
            s.editor.entity_id(),
            s.session.docs.entity_id(),
        )
    });

    // 2. Open Settings → Experimental Features and choose the ADE View.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Experimental, w, cx));
    cx.run_until_parked();
    draw(cx);
    let switch_on = cx
        .debug_bounds("workspace-view-Agent")
        .expect("the ADE View heads Experimental Features");
    cx.simulate_click(switch_on.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Agent);
        let t = cx.palette();
        assert_eq!(t.agent(), t.canvas);
        assert!(s.agent.bench.read(cx).is_global_tabs());
        assert_eq!(s.editor.read(cx).chrome_inset(cx), 0.);
        assert!(s.files(cx).opened().is_some(), "open document survives switch");
        assert_eq!(s.agent.bench.entity_id(), wb_id);
        assert_eq!(s.explorer.view.entity_id(), explorer_id);
        assert_eq!(s.editor.entity_id(), editor_id);
        assert_eq!(s.session.docs.entity_id(), docs_id);
    });
    assert!(
        cx.debug_bounds("agent-sidebar").is_some(),
        "Agent view swaps left outer shell to AgentSidebarColumn"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_some(),
        "Agent view paints top-right Inspector toggle"
    );
    assert!(
        cx.debug_bounds("workspace-view-switcher").is_none(),
        "Agent view has no view switcher in Header"
    );
    assert!(
        cx.debug_bounds("header-changes").is_none(),
        "Agent view hides Files-shell header clutter"
    );

    // 3. Re-open Settings → Experimental Features and choose the IDE View -> back to Files shell.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Experimental, w, cx));
    cx.run_until_parked();
    draw(cx);
    let switch_off = cx
        .debug_bounds("workspace-view-Files")
        .expect("the IDE View stays reachable in Experimental Features");
    cx.simulate_click(switch_off.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Files);
        let t = cx.palette();
        assert_eq!(t.agent(), t.auxiliary());
        assert!(!s.agent.bench.read(cx).is_global_tabs());
        assert!(s.files(cx).opened().is_some(), "open document survives round-trip");
        assert_eq!(s.agent.bench.entity_id(), wb_id);
        assert_eq!(s.explorer.view.entity_id(), explorer_id);
        assert_eq!(s.editor.entity_id(), editor_id);
        assert_eq!(s.session.docs.entity_id(), docs_id);
    });
    assert!(cx.debug_bounds("agent-sidebar").is_none());
    assert!(cx.debug_bounds("workspace-view-switcher").is_none());
    assert!(cx.debug_bounds("header-changes").is_some());
}

#[gpui::test]
fn agent_view_shared_user_account_footer_signs_in_and_opens_account_menu(
    cx: &mut TestAppContext,
) {
    use crate::cloud::auth::{Status, sign_in_fixture};
    use crate::features::cloud::account;

    let (view, cx) = setup_agent_view(cx);
    // 1. Signed-out state: ADE sidebar renders the shared Sign in footer row
    //    and opens the shared CloudSignInDialog on click.
    let (broker, browser, control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-out account", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    draw(cx);
    let sign_in_row = cx
        .debug_bounds("agent-sidebar-sign-in")
        .expect("ADE sidebar paints shared Sign in footer when signed out");
    assert!(cx.debug_bounds("agent-sidebar-account").is_none());
    assert!(cx.debug_bounds("agent-sidebar-cloud-projects").is_none());

    cx.simulate_click(sign_in_row.center(), Modifiers::none());
    draw(cx);
    assert_eq!(control.starts(), 0);
    assert!(
        cx.debug_bounds("cloud-sign-in-dialog").is_some(),
        "clicking Sign in in ADE sidebar opens the shared Sign-In dialog"
    );
    command(&view, cx, Command::Escape);
    draw(cx);

    // 2. Signed-in state: footer switches to avatar + email and opens the
    //    shared Account menu (email / Account / Settings / Sign out).
    let (broker, browser) =
        crate::cloud::auth::responding_account_fixture(with_catalog(cloud_project_responder()));
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-in account", &|_, cx| {
        account::has_account(cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-sign-in").is_none());
    let account_row = cx
        .debug_bounds("agent-sidebar-account")
        .expect("ADE sidebar paints shared signed-in Account footer");
    cx.simulate_click(account_row.center(), Modifiers::none());
    draw(cx);
    draw(cx);
    let email = cx
        .update(|_, cx| account::snapshot(cx))
        .and_then(|s| s.account)
        .map(|a| a.email)
        .expect("signed-in account email");
    let email_row: &'static str = Box::leak(format!("menu-item:{email}").into_boxed_str());
    let account_item: &'static str = Box::leak(
        format!(
            "menu-item:{}",
            crate::localization::t("settings.sidebar.account")
        )
        .into_boxed_str(),
    );
    let settings_item: &'static str = Box::leak(
        format!(
            "menu-item:{}",
            crate::localization::t("shell.navigation.settings")
        )
        .into_boxed_str(),
    );
    let sign_out_item: &'static str = Box::leak(
        format!(
            "menu-item:{}",
            crate::localization::t("settings.account.signOut")
        )
        .into_boxed_str(),
    );
    assert!(cx.debug_bounds(email_row).is_some());
    assert!(cx.debug_bounds(account_item).is_some());
    assert!(cx.debug_bounds(settings_item).is_some());
    let sign_out_bounds = cx
        .debug_bounds(sign_out_item)
        .expect("shared Account menu offers Sign out");
    cx.simulate_click(sign_out_bounds.center(), Modifiers::none());
    settle_cloud(&view, cx, "signed out via ADE sidebar menu", &|_, cx| {
        !account::has_account(cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-account").is_none());
    assert!(cx.debug_bounds("agent-sidebar-sign-in").is_some());
}

#[gpui::test]
fn agent_view_lists_cloud_projects_switches_to_cloud_and_returns_to_this_mac(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) =
        crate::cloud::auth::responding_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog hydrated in ADE view", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    assert!(cx.debug_bounds("agent-sidebar-machine").is_some());
    assert!(cx.debug_bounds("agent-sidebar-cloud-projects").is_some());
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("ADE sidebar lists signed-in Cloud Project alongside This Mac");

    // Clicking the Cloud Machine heading only toggles expand/collapse and does
    // NOT switch the main canvas or hosted workspace; hovering reveals the
    // expand/collapse chevron and `+` button, and only clicking `+` opens a
    // blank new chat on that Cloud Machine.
    cx.simulate_click(cloud_row.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none(),
            "clicking a Cloud Machine heading must only expand/collapse, not switch pages"
        );
    });
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-project-a")
        .expect("Cloud Machine heading displays its expand/collapse chevron beside the name");
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("hovering a Cloud Machine heading shows its `+` new-chat button");
    assert!(
        cloud_chevron.right() <= cloud_plus.left(),
        "`+` action stays anchored at the far right, to the right of the name chevron"
    );
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("project-preparation").is_none(),
        "ADE sidebar Cloud Machine `+` switch must not trigger full-window loading overlay"
    );
    settle_cloud(&view, cx, "hosted Cloud Project entered in ADE view", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).hosted_project().as_deref() == Some("project-a")
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.agent.launcher.read(cx).is_hosted());
        assert_eq!(s.hosted_project(cx).as_deref(), Some("project-a"));
    });

    // Clicking This Mac heading only toggles expand/collapse; hovering reveals
    // its chevron + `+` button, and clicking `+` opens a blank new chat on This Mac.
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac machine header");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.hosted_project(cx).as_deref(),
            Some("project-a"),
            "clicking This Mac heading must only fold/unfold, not switch away from Cloud"
        );
    });
    cx.simulate_mouse_move(this_mac.center(), None, Modifiers::none());
    draw(cx);
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("This Mac heading displays its expand/collapse chevron beside the name");
    let local_plus = cx
        .debug_bounds("agent-sidebar-new-chat-local")
        .expect("hovering This Mac heading shows its `+` new-chat button");
    assert!(
        local_chevron.right() <= local_plus.left(),
        "This Mac `+` action stays anchored at the far right, to the right of the name chevron"
    );
    cx.simulate_click(local_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to local This Mac workspace", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.launcher.read(cx).is_hosted());
        assert!(s.hosted_project(cx).is_none());
    });
}

#[gpui::test]
fn ade_homepage_place_picker_switches_between_this_mac_and_cloud_computer(
    cx: &mut TestAppContext,
) {
    use crate::cloud::auth::{Status, sign_in_fixture};
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    // 1. Signed-out state: Cloud computer row offers Set up and opens Sign-In.
    let (broker, browser, _control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-out account", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    draw(cx);
    let trigger = cx
        .debug_bounds("launcher-folder")
        .expect("ADE homepage place trigger renders");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let setup = cx
        .debug_bounds("place-cloud-setup")
        .expect("Cloud computer offers Set up when not signed in");
    assert!(cx.debug_bounds("place-machine-cloud").is_none());
    cx.simulate_click(setup.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("cloud-sign-in-dialog").is_some(),
        "clicking Set up opens Cloud sign-in dialog"
    );
    command(&view, cx, Command::Escape);
    draw(cx);

    // 2. Signed-in with Cloud enabled: Cloud computer is ready with its projects.
    let (broker, browser) =
        crate::cloud::auth::responding_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog hydrated for place picker", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("place-cloud-setup").is_none());
    assert!(cx.debug_bounds("place-machine-cloud").is_some());
    assert!(cx.debug_bounds("place-cloud-add-folder").is_some());
    let cloud_project = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("Cloud Machine listed directly in place menu");
    cx.simulate_click(cloud_project.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("project-preparation").is_none(),
        "switching to a Cloud Machine on ADE blank chat must not cover the window with loading"
    );
    assert!(
        cx.debug_bounds("launcher-page").is_some(),
        "ADE blank chat stays live and mounted while Cloud Machine connects silently"
    );
    assert!(
        cx.debug_bounds("launcher-cloud-status").is_some(),
        "Cloud Machine status indicator renders beside the computer name on the click frame"
    );
    assert!(
        cx.debug_bounds("launcher-place-livery").is_none(),
        "Cloud Machine tray uses the clean unified gray surface without a decorative livery banner"
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.launcher.read(cx).effective_cloud_project().as_deref(),
            Some("project-a")
        );
    });
    settle_cloud(&view, cx, "entered hosted Cloud project via place picker", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).hosted_project().as_deref() == Some("project-a")
    });
    draw(cx);

    // 3. Hosted Cloud launcher in ADE View keeps the place trigger and returns
    //    cleanly to This Mac from inside the same menu.
    let trigger = cx
        .debug_bounds("launcher-folder")
        .expect("ADE place trigger stays visible on hosted Cloud launcher");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let this_mac = cx
        .debug_bounds("place-machine-local")
        .expect("This Mac row in place menu");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac via place picker", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.launcher.read(cx).is_hosted());
        assert!(s.hosted_project(cx).is_none());
    });
}

#[gpui::test]
fn ade_blank_composer_zero_rebuild_and_hot_machine_pool_roundtrip(cx: &mut TestAppContext) {
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) =
        crate::cloud::auth::responding_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    // Record the initial blank launcher tab and its exact TextInput EntityId,
    // and type a draft message before switching Machines.
    let (initial_tab, initial_input_id) = view.update(cx, |s, cx| {
        let (_, tab) = s
            .agent
            .bench
            .read(cx)
            .active_blank_launcher()
            .expect("blank launcher mounted on This Mac");
        let input = s
            .agent
            .launcher
            .read(cx)
            .tab_input(tab)
            .expect("TextInput created on blank launcher");
        input.update(cx, |ti, cx| ti.set_text("keep my draft alive", cx));
        (tab, input.entity_id())
    });
    draw(cx);

    // 1. Switch blank composer from This Mac -> Cloud Machine `project-a` via place picker.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let cloud_row = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("project-a in place menu");
    cx.simulate_click(cloud_row.center(), Modifiers::none());
    draw(cx);

    // Immediately on click frame (while connecting silently): ZERO tab/TextInput rebuild!
    assert!(cx.debug_bounds("project-preparation").is_none());
    assert!(cx.debug_bounds("launcher-cloud-status").is_some());
    assert!(cx.debug_bounds("launcher-place-livery").is_none());
    view.read_with(cx, |s, cx| {
        let (_, tab) = s
            .agent
            .bench
            .read(cx)
            .active_blank_launcher()
            .expect("same blank launcher stays mounted while connecting");
        let input = s.agent.launcher.read(cx).tab_input(tab).expect("TextInput");
        assert_eq!(tab, initial_tab, "switching to Cloud must not recreate launcher tab");
        assert_eq!(
            input.entity_id(),
            initial_input_id,
            "switching to Cloud must not recreate TextInput"
        );
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });

    // Wait for `project-a` to reach `Live` in MachinePool.
    settle_cloud(&view, cx, "project-a live in MachinePool", &|s, cx| {
        s.agent.launcher.read(cx).is_cloud_live("project-a")
            && s.hosted_project(cx).as_deref() == Some("project-a")
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(tab, initial_tab);
        assert_eq!(
            input.entity_id(),
            initial_input_id,
            "completing silent Cloud connect must not rebuild TextInput"
        );
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });

    assert!(
        cx.debug_bounds("toggle-right-sidebar-cloud").is_some(),
        "switching to Cloud Computer switches the top-right toggle to the Cloud emblem"
    );
    // 2. Switch back to This Mac via its `+` button: TextInput & draft survive AND `project-a` stays Live in pool!
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac header");
    cx.simulate_mouse_move(this_mac.center(), None, Modifiers::none());
    draw(cx);
    let local_plus = cx
        .debug_bounds("agent-sidebar-new-chat-local")
        .expect("This Mac `+` button");
    cx.simulate_click(local_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar-local").is_some(),
        "returning to This Mac restores the local computer emblem on the top-right toggle"
    );
    view.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(tab, initial_tab);
        assert_eq!(input.entity_id(), initial_input_id);
        assert_eq!(input.read(cx).text(), "keep my draft alive");
        assert!(
            s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "returning to This Mac must keep project-a hot in MachinePool"
        );
    });

    // 3. Switch back to `project-a` via its `+` button: 0ms HOT HIT on frame 1 (before any settle_cloud)!
    let cloud_sidebar_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a header in ADE sidebar");
    cx.simulate_mouse_move(cloud_sidebar_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` button in ADE sidebar");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar-cloud").is_some(),
        "hot return to Cloud Computer switches the top-right toggle back to Cloud immediately"
    );
    view.read_with(cx, |s, cx| {
        assert!(
            s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "project-a stays Live on instant return"
        );
        assert_eq!(
            s.agent.launcher.read(cx).hosted_project().as_deref(),
            Some("project-a"),
            "hot MachinePool hit activates Cloud Machine on frame 1 with zero reconnect wait"
        );
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(tab, initial_tab);
        assert_eq!(input.entity_id(), initial_input_id);
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });
}

#[gpui::test]
fn ade_cloud_sessions_unify_into_library_spaces_and_split_cards(cx: &mut TestAppContext) {
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::{CatalogState, account};

    let base = with_catalog(cloud_project_responder());
    let responder: crate::cloud::auth::Responder = std::sync::Arc::new(move |request| {
        if request.path.ends_with("/access/surfaces") {
            return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
        }
        if request.path.ends_with("/agents/sessions") {
            return Ok(serde_json::json!({"data": [
                {
                    "id": "cloud-team-1",
                    "agent_id": "agent-a",
                    "title": "Cloud Standup",
                    "mode": "cloud_pi",
                    "visibility": "project",
                    "updated_at": "2026-12-03T02:00:00Z"
                },
                {
                    "id": "cloud-priv-1",
                    "agent_id": "agent-a",
                    "title": "Cloud Investigation",
                    "mode": "cloud_pi",
                    "visibility": "private",
                    "updated_at": "2026-12-03T01:00:00Z"
                }
            ]}));
        }
        base(request)
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a listed in ADE sidebar");
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` action");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "cloud sessions reconciled into Sessions Library", &|s, cx| {
        let machine = Machine::cloud("project-a");
        s.agent
            .sessions
            .read(cx)
            .listed_rows(&Place::loose(machine))
            .len()
            == 2
    });
    draw(cx);

    // Both server-synced Cloud sessions live inside unified Sessions::Library under Machine::Cloud("project-a"),
    // render as unified sidebar rows, and support user-created Cloud Spaces + multi-pane split Cards.
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());

    let (cloud_space_id, team_card_id) = view.update(cx, |s, cx| {
        let machine = Machine::cloud("project-a");
        let rows = s
            .agent
            .sessions
            .read(cx)
            .listed_rows(&Place::loose(machine.clone()));
        assert_eq!(rows.len(), 2);
        let team_card = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("cloud-team-1"))
            .expect("Team Channel reconciled")
            .clone();
        let priv_card = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("cloud-priv-1"))
            .expect("Private Cloud session reconciled")
            .clone();
        assert!(team_card.sessions[0].shared);
        assert!(!priv_card.sessions[0].shared);
        assert_eq!(
            s.agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::Local))
                .len(),
            0,
            "Cloud sessions never leak into This Mac"
        );

        let space_id = s.agent.sessions.update(cx, |sess, cx| {
            sess.new_space(
                machine.clone(),
                "Cloud Ops".into(),
                Some(team_card.id.clone()),
                cx,
            )
        });
        // Move private session card into the same Cloud Space and archive works cleanly.
        s.agent.sessions.update(cx, |sess, cx| {
            sess.move_card(
                &priv_card.id,
                Place {
                    machine,
                    space: Some(space_id.clone()),
                },
                None,
                cx,
            );
        });
        (space_id, team_card.id)
    });
    draw(cx);

    // Space heading and both Cloud cards render under project-a's Cloud Space.
    let heading_selector: &'static str =
        Box::leak(format!("agent-sidebar-heading-{cloud_space_id}").into_boxed_str());
    assert!(
        cx.debug_bounds(heading_selector).is_some(),
        "Cloud Machine Space renders in ADE sidebar"
    );
    view.read_with(cx, |s, cx| {
        let in_space = s.agent.sessions.read(cx).listed_rows(&Place {
            machine: Machine::cloud("project-a"),
            space: Some(cloud_space_id.clone()),
        });
        assert_eq!(in_space.len(), 2);
        assert!(in_space.iter().any(|c| c.id == team_card_id));
    });
}

#[gpui::test]
fn right_clicking_a_computer_customizes_its_name_shape_and_color(cx: &mut TestAppContext) {
    use crate::ui::components::{COMPUTER_COLORS, ComputerShape};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);

    // Right-click This Mac heading to open its context menu.
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading renders");
    cx.simulate_mouse_down(heading.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(heading.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let customize_item = cx
        .debug_bounds("agent-sidebar-customize-computer")
        .expect("Customize… menu item appears on right-click");
    cx.simulate_click(customize_item.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    assert!(
        cx.debug_bounds("agent-sidebar-customize-sheet").is_some(),
        "floating customization sheet opens"
    );

    // Pick 1984 Macintosh shape and Steel Blue quiet swatch.
    let mac1984 = cx
        .debug_bounds("computer-shape-mac1984")
        .expect("1984 Macintosh shape button");
    cx.simulate_click(mac1984.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let steel_blue = cx
        .debug_bounds("computer-color-1")
        .expect("Steel Blue quiet color swatch");
    cx.simulate_click(steel_blue.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        let saved = s
            .agent
            .sessions
            .read(cx)
            .library()
            .computer_identities
            .get("local")
            .cloned()
            .expect("local computer identity persisted");
        assert_eq!(saved.shape, ComputerShape::Mac1984);
        assert_eq!(saved.color, COMPUTER_COLORS[1]);
    });

    // Escape closes the customization sheet cleanly.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-customize-sheet").is_none(),
        "Escape dismisses the customization sheet"
    );
}

#[gpui::test]
fn ade_team_cloud_visibility_badges_composer_toggle_and_lock_unlock_flow(
    cx: &mut TestAppContext,
) {
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{Arc, Mutex};

    let patch_calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let base = cloud_project_responder();
    let responder: crate::cloud::auth::Responder = Arc::new({
        let patch_calls = patch_calls.clone();
        move |request| {
            if request.path.ends_with("/organizations/") {
                return Ok(serde_json::json!({"code": 0, "data": [
                    {
                        "id": "org-personal",
                        "name": "Personal",
                        "is_default": true,
                        "can_create_projects": true
                    },
                    {
                        "id": "org-team",
                        "name": "Product Team",
                        "is_default": false,
                        "can_create_projects": true
                    }
                ]}));
            }
            if request.path.contains("/projects/") && !request.path.contains("/projects/project-") {
                return Ok(serde_json::json!({"code": 0, "data": [
                    {
                        "id": "project-a",
                        "name": "Product Team Cloud",
                        "org_id": "org-team",
                        "updated_at": "2026-12-04T02:00:00Z"
                    },
                    {
                        "id": "project-personal",
                        "name": "Personal Cloud",
                        "org_id": "org-personal",
                        "updated_at": "2026-12-04T01:00:00Z"
                    }
                ]}));
            }
            if request.path.ends_with("/access/surfaces") {
                return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
            }
            if request.method == "PATCH" && request.path.ends_with("/visibility") {
                let vis = request
                    .body
                    .as_ref()
                    .and_then(|b| b["visibility"].as_str())
                    .unwrap_or("private")
                    .to_owned();
                patch_calls
                    .lock()
                    .unwrap()
                    .push((request.path.clone(), vis.clone()));
                let sid = request
                    .path
                    .trim_end_matches("/visibility")
                    .rsplit('/')
                    .next()
                    .unwrap_or("own-shared")
                    .to_owned();
                return Ok(serde_json::json!({
                    "id": sid,
                    "agent_id": "agent-a",
                    "title": "My Team Task",
                    "mode": "cloud_pi",
                    "visibility": vis,
                    "owner_user_id": "alice",
                    "owner_name": "Alice",
                    "updated_at": "2026-12-04T02:10:00Z"
                }));
            }
            if request.path.ends_with("/agents/sessions") {
                return Ok(serde_json::json!({"data": [
                    {
                        "id": "own-shared",
                        "agent_id": "agent-a",
                        "title": "My Team Task",
                        "mode": "cloud_pi",
                        "visibility": "project",
                        "owner_user_id": "alice",
                        "owner_name": "Alice",
                        "updated_at": "2026-12-04T02:03:00Z"
                    },
                    {
                        "id": "own-locked",
                        "agent_id": "agent-a",
                        "title": "My Private Draft",
                        "mode": "cloud_pi",
                        "visibility": "private",
                        "owner_user_id": "alice",
                        "owner_name": "Alice",
                        "updated_at": "2026-12-04T02:02:00Z"
                    },
                    {
                        "id": "teammate-task",
                        "agent_id": "agent-a",
                        "title": "Lin's Research",
                        "mode": "cloud_pi",
                        "visibility": "project",
                        "owner_user_id": "user-lin",
                        "owner_name": "Lin",
                        "updated_at": "2026-12-04T02:01:00Z"
                    }
                ]}));
            }
            base(request)
        }
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(
        &view,
        cx,
        "team and personal cloud machines loaded",
        &|s, cx| {
            let has_catalog = matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if entries.len() == 2
            );
            let has_machines = crate::features::cloud::global_machines_read(cx)
                .is_some_and(|m| m.machines().len() >= 2);
            account::has_account(cx) && has_catalog && has_machines
        },
    );
    draw(cx);

    // 1. Open Team Cloud Computer (`project-a`): composer shows Team visible | Only me toggle.
    let team_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("Team Cloud Computer listed");
    cx.simulate_mouse_move(team_row.center(), None, Modifiers::none());
    draw(cx);
    let team_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("Team Cloud `+` button");
    cx.simulate_click(team_plus.center(), Modifiers::none());
    settle_cloud(
        &view,
        cx,
        "Team Cloud tasks reconciled",
        &|s, cx| {
            let rows = s
                .agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::cloud("project-a")));
            rows.len() == 3 && s.agent.launcher.read(cx).is_team_cloud_project("project-a", cx)
        },
    );
    draw(cx);

    assert!(
        cx.debug_bounds("launcher-cloud-team-visible").is_some(),
        "Team Cloud composer renders Team visible segment"
    );
    assert!(
        cx.debug_bounds("launcher-cloud-only-me").is_some(),
        "Team Cloud composer renders Only me segment"
    );

    // Verify "mark exceptions only" in the sidebar:
    // - own-shared: no lock, no owner avatar
    // - own-locked: lock icon after title, no owner avatar
    // - teammate-task: owner avatar on right, no lock icon
    let (own_shared_id, own_locked_id, teammate_id) = view.read_with(cx, |s, cx| {
        let rows = s
            .agent
            .sessions
            .read(cx)
            .listed_rows(&Place::loose(Machine::cloud("project-a")));
        let find = |tid: &str| {
            rows.iter()
                .find(|c| c.sessions[0].thread_id() == Some(tid))
                .expect(tid)
                .id
                .clone()
        };
        (find("own-shared"), find("own-locked"), find("teammate-task"))
    });
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    assert!(cx.debug_bounds(leak(format!("agent-sidebar-lock-{own_shared_id}"))).is_none());
    assert!(cx.debug_bounds(leak(format!("agent-sidebar-owner-{own_shared_id}"))).is_none());
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-lock-{own_locked_id}"))).is_some(),
        "own locked task shows lock icon after title"
    );
    assert!(cx.debug_bounds(leak(format!("agent-sidebar-owner-{own_locked_id}"))).is_none());
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-owner-{teammate_id}"))).is_some(),
        "teammate task shows owner avatar on right"
    );
    assert!(cx.debug_bounds(leak(format!("agent-sidebar-lock-{teammate_id}"))).is_none());

    // 2. Right-click own team-visible card -> click "Lock, only me" -> immediate PATCH (no dialog).
    let shared_card_bounds = cx
        .debug_bounds("agent-sidebar-row-0")
        .expect("own-shared row rendered");
    cx.simulate_mouse_down(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let lock_item = cx
        .debug_bounds("agent-sidebar-card-lock")
        .expect("Lock menu item shown on own team-visible task");
    cx.simulate_click(lock_item.center(), Modifiers::none());
    settle_cloud(&view, cx, "own-shared locked via PATCH", &|s, cx| {
        s.agent
            .sessions
            .read(cx)
            .library()
            .card(&own_shared_id)
            .is_some_and(|c| !c.sessions[0].shared)
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-unlock-dialog").is_none(),
        "locking requires no confirmation dialog"
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-lock-{own_shared_id}"))).is_some(),
        "locked task now displays lock icon after title"
    );

    // 3. Right-click own locked card -> click "Share with team" -> confirmation dialog -> confirm PATCH.
    cx.simulate_mouse_down(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let unlock_item = cx
        .debug_bounds("agent-sidebar-card-unlock")
        .expect("Share with team menu item shown on own locked task");
    cx.simulate_click(unlock_item.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-unlock-dialog").is_some(),
        "unlocking opens confirmation dialog warning teammates will see prior history"
    );
    let confirm_btn = cx
        .debug_bounds("agent-sidebar-unlock-confirm-btn")
        .expect("unlock confirm button");
    cx.simulate_click(confirm_btn.center(), Modifiers::none());
    settle_cloud(&view, cx, "own-shared unlocked via PATCH", &|s, cx| {
        s.agent
            .sessions
            .read(cx)
            .library()
            .card(&own_shared_id)
            .is_some_and(|c| c.sessions[0].shared)
    });
    draw(cx);
    assert!(cx.debug_bounds(leak(format!("agent-sidebar-lock-{own_shared_id}"))).is_none());
    assert_eq!(
        *patch_calls.lock().unwrap(),
        vec![
            ("/agents/sessions/own-shared/visibility".to_owned(), "private".to_owned()),
            ("/agents/sessions/own-shared/visibility".to_owned(), "project".to_owned()),
        ]
    );

    // 4. Switch to Personal Cloud Computer (`project-personal`): NO visibility toggle!
    let personal_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-personal")
        .expect("Personal Cloud Computer listed");
    cx.simulate_mouse_move(personal_row.center(), None, Modifiers::none());
    draw(cx);
    let personal_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-personal")
        .expect("Personal Cloud `+` button");
    cx.simulate_click(personal_plus.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-cloud-team-toggle").is_none(),
        "Personal Cloud Computer hides visibility toggle"
    );
}

#[gpui::test]
fn agent_sidebar_renders_vertical_guides_and_animates_disclosure_like_ide_view(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sidebar = view.read_with(cx, |s, _| s.agent.sidebar.clone());
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    // 0. Before any sessions exist, an expanded empty computer still renders
    //    its vertical guide and quiet Empty placeholder, and folds cleanly.
    cx.run_until_parked();
    draw(cx);
    let empty_heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("empty This Mac heading");
    let empty_placeholder = cx
        .debug_bounds("agent-sidebar-machine-empty-local")
        .expect("empty expanded computer shows Empty placeholder");
    assert!(
        cx.debug_bounds("agent-sidebar-guide-local").is_some(),
        "empty expanded computer still shows vertical guide beside Empty placeholder"
    );
    assert!(empty_placeholder.top() >= empty_heading.bottom());

    let work = sessions.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        work
    });
    let first_card = sessions
        .read_with(cx, |s, _| s.card_for_test("Weekly report"))
        .unwrap();
    sessions.update(cx, |s, cx| {
        s.move_for_test(&first_card, Some(work.clone()), cx);
    });
    cx.run_until_parked();
    draw(cx);

    // 1. Hydration does not animate; expanded computer and Space each paint a
    //    1px vertical tree guide aligned like IDE View's Explorer.
    sidebar.read_with(cx, |s, _| {
        assert!(!s.motion().is_running(), "initial hydration must not animate");
    });
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading");
    let machine_guide = cx
        .debug_bounds("agent-sidebar-guide-local")
        .expect("expanded computer renders a vertical guide line");
    let space_guide_selector =
        Box::leak(format!("agent-sidebar-space-guide-{work}").into_boxed_str());
    let space_guide = cx
        .debug_bounds(space_guide_selector)
        .expect("expanded Space renders a nested vertical guide line");
    assert!(
        (f32::from(machine_guide.size.width) - 1.).abs() < 0.01,
        "computer guide is a 1px vertical line: {machine_guide:?}"
    );
    assert!(
        (f32::from(space_guide.size.width) - 1.).abs() < 0.01,
        "Space guide is a 1px vertical line: {space_guide:?}"
    );
    assert!(
        machine_guide.top() >= heading.bottom(),
        "computer guide starts beneath its heading"
    );
    assert!(
        space_guide.left() > machine_guide.left(),
        "nested Space guide sits indented inside its computer's guide"
    );

    // 2. Folding This Mac starts a smooth closing disclosure while removing
    //    live selectors immediately (retracting rows are inert ghosts).
    let started = std::time::Instant::now();
    cx.simulate_click(heading.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "closing ghosts do not expose live row selectors"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-guide-local").is_none(),
        "closing ghosts do not expose live guide selectors"
    );
    let folded_heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("folded machine heading");
    let folded_count = cx
        .debug_bounds("agent-sidebar-machine-count-local")
        .expect("folded machine shows its conversation count inline beside the name");
    let folded_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("folded machine shows its disclosure chevron");
    assert!(
        folded_count.right() <= folded_chevron.left(),
        "conversation count sits immediately beside the machine name before the chevron ({folded_count:?} vs {folded_chevron:?})"
    );
    assert!(
        folded_chevron.right() < folded_heading.right() - px(40.),
        "conversation count stays tucked next to the machine name instead of the far right edge ({folded_chevron:?} inside {folded_heading:?})"
    );
    if started.elapsed() < std::time::Duration::from_millis(180) {
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure("machine:local").is_some(),
                "folding a computer starts the 220ms trapezoid disclosure"
            );
        });
    }

    // 3. Expanding This Mac animates back open and restores the vertical guide.
    let started = std::time::Instant::now();
    let heading = cx.debug_bounds("agent-sidebar-machine").unwrap();
    cx.simulate_click(heading.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_some());
    if started.elapsed() < std::time::Duration::from_millis(180) {
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure("machine:local").is_some(),
                "expanding a computer animates smoothly"
            );
        });
    }

    // 4. Folding a Space animates its nested disclosure.
    let space_heading_selector =
        Box::leak(format!("agent-sidebar-heading-{work}").into_boxed_str());
    let space_heading = cx
        .debug_bounds(space_heading_selector)
        .expect("Space heading");
    let started = std::time::Instant::now();
    cx.simulate_click(space_heading.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds(space_guide_selector).is_none());
    if started.elapsed() < std::time::Duration::from_millis(180) {
        let space_key = format!("space:{work}");
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure(&space_key).is_some(),
                "folding a Space animates its nested disclosure"
            );
        });
    }

    // 5. Reduced motion lands immediately without running a timeline.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let heading = cx.debug_bounds("agent-sidebar-machine").unwrap();
    cx.simulate_click(heading.center(), Modifiers::none());
    draw(cx);
    sidebar.read_with(cx, |s, _| {
        assert_eq!(s.motion().disclosure("machine:local"), None);
        assert!(!s.motion().is_running());
    });
}

#[gpui::test]
fn new_chat_row_lives_at_top_of_sidebar_and_targets_selected_machine(cx: &mut TestAppContext) {
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::{CatalogState, account};

    let base = with_catalog(cloud_project_responder());
    let responder: crate::cloud::auth::Responder = std::sync::Arc::new(move |request| {
        if request.path.ends_with("/access/surfaces") {
            return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
        }
        if request.path.ends_with("/agents/sessions") {
            return Ok(serde_json::json!({"data": [
                {
                    "id": "cloud-team-1",
                    "agent_id": "agent-a",
                    "title": "Cloud Standup",
                    "mode": "cloud_pi",
                    "visibility": "project",
                    "updated_at": "2026-12-03T02:00:00Z"
                }
            ]}));
        }
        base(request)
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let sidebar_bounds = cx
        .debug_bounds("agent-sidebar")
        .expect("left Agent sidebar painted");
    let new_chat_bounds = cx
        .debug_bounds("agent-sidebar-new-thread")
        .expect("New chat first row painted in left Agent sidebar");
    let machine_bounds = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading painted below New chat");

    // 1. Traffic-light strip stays clean: New chat lives inside the sidebar list,
    // aligned to the machine column, right above This Mac, with no search row.
    assert!(
        new_chat_bounds.top() >= sidebar_bounds.top(),
        "New chat sits inside the sidebar list below the traffic-light strip ({new_chat_bounds:?} vs {sidebar_bounds:?})"
    );
    assert!(
        new_chat_bounds.bottom() < machine_bounds.top(),
        "New chat sits directly above This Mac ({new_chat_bounds:?} vs {machine_bounds:?})"
    );
    assert!(
        (new_chat_bounds.left() - machine_bounds.left()).abs() <= px(0.5)
            && (new_chat_bounds.right() - machine_bounds.right()).abs() <= px(0.5),
        "New chat aligns horizontally with computer rows ({new_chat_bounds:?} vs {machine_bounds:?})"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "no permanent search row is painted by default"
    );

    // 2. Clicking New chat with a Local card selected targets This Mac.
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::Local);
    });
    cx.simulate_click(new_chat_bounds.center(), Modifiers::none());
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::Local);
    });

    // 3. Open a Cloud machine card, then click New chat: opens on that Cloud machine.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a listed in ADE sidebar");
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` action");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "project-a live and synced", &|s, cx| {
        s.agent.launcher.read(cx).is_cloud_live("project-a")
            && !s
                .agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::cloud("project-a")))
                .is_empty()
    });
    let cloud_card_id = sessions.read_with(cx, |s, _| {
        s.listed_rows(&Place::loose(Machine::cloud("project-a")))[0]
            .id
            .clone()
    });
    cx.update(|window, cx| {
        sessions.update(cx, |s, cx| s.show_card(&cloud_card_id, None, window, cx));
    });
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::cloud("project-a"));
    });

    draw(cx);
    let new_chat_bounds = cx.debug_bounds("agent-sidebar-new-thread").unwrap();
    cx.simulate_click(new_chat_bounds.center(), Modifiers::none());
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(
            s.active_machine(),
            Machine::cloud("project-a"),
            "New chat opens on the selected card's Cloud machine"
        );
    });
}
