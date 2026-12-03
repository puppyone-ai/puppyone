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

    // Toggle Files drawer open and verify the three top-level computer resource
    // tabs (Files | Screen | History) sit side by side without a separate Preview tab.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    let header_bounds = cx
        .debug_bounds("inspector-drawer-header")
        .expect("inspector drawer header");
    let files_bounds = cx
        .debug_bounds("inspector-tab-files")
        .expect("Files primary tab");
    let screen_bounds = cx
        .debug_bounds("inspector-tab-screen")
        .expect("Screen primary tab");
    let changes_bounds = cx
        .debug_bounds("inspector-tab-changes")
        .expect("Changes / History secondary tab");
    assert!(
        screen_bounds.origin.x > files_bounds.origin.x
            && changes_bounds.origin.x > screen_bounds.right() + px(8.),
        "primary resources (Files, Screen) sit on the left and secondary Changes/History sits on the right"
    );
    assert!(
        changes_bounds.right() <= header_bounds.right(),
        "secondary tab fits inside header bounds"
    );
    assert!(
        cx.debug_bounds("inspector-tab-preview").is_none(),
        "Preview nests inside Files rather than occupying a top-level resource tab"
    );

    // Clicking Screen on a plain local folder shows the quiet empty state on
    // canvas ground while keeping AgentBench on the main canvas.
    let screen_tab = cx.debug_bounds("inspector-tab-screen").unwrap().center();
    cx.simulate_click(screen_tab, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        use crate::ui::appearance::ActiveAppearance as _;
        assert!(s.right_shows(Surface::Screen, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), cx.palette().canvas);
    });
    assert!(cx.debug_bounds("context-screen-empty").is_some());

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

    // Opening a file referenced by an Agent slides out Preview again.
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::OpenAgentFile {
                root: dir.path().to_path_buf(),
                path: "hello.md".into(),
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

    // Archiving a sleeping chat files it away; restoring reopens it in a tab.
    sidebar.update(cx, |s, cx| s.archive_for_test(&report, cx));
    assert_eq!(sidebar.read_with(cx, |s, _| s.archived_len_for_test()), 1);
    assert!(
        sidebar
            .read_with(cx, |s, _| s.card_for_test("Fix login"))
            .is_none()
    );
    sidebar.update_in(cx, |s, w, cx| s.restore_for_test(0, w, cx));
    cx.run_until_parked();
    assert_eq!(sidebar.read_with(cx, |s, _| s.archived_len_for_test()), 0);
    assert!(sidebar.read_with(cx, |s, _| s.is_open_for_test(&report)));

    // An archived Space takes its chats along.
    let weekly = sidebar
        .read_with(cx, |s, _| s.card_for_test("Weekly report"))
        .unwrap();
    sidebar.update(cx, |s, cx| {
        s.move_for_test(&weekly, Some(work.clone()), cx);
        s.archive_space_for_test(&work, cx);
    });
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert!(
        rows.iter().all(|(_, title, _)| title != "Weekly report"),
        "{rows:?}"
    );
    assert_eq!(sidebar.read_with(cx, |s, _| s.archived_len_for_test()), 1);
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
    // panel-right toggle button pinned flush with the trailing titlebar inset.
    assert!(!right_open(cx));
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

    // Open in headerless mode: the collapse toggle sits at the exact same
    // top-right pixel coordinates so a second click collapses without moving
    // the pointer.
    let open_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("open right sidebar keeps collapse toggle in inspector header");
    assert!(
        (open_toggle.origin.x - closed_toggle.origin.x).abs() <= px(1.0)
            && (open_toggle.origin.y - closed_toggle.origin.y).abs() <= px(1.0),
        "toggle stays pinned across open/close: closed={closed_toggle:?}, open={open_toggle:?}"
    );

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

    command(&view, cx, Command::SearchSessions);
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
    let frame = cx.debug_bounds("agent-sidebar-search").unwrap();
    assert!(
        (pinned.top() - frame.bottom()).abs() < px(8.),
        "pinned under the search: {pinned:?} vs {frame:?}"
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
    assert!(
        cx.debug_bounds("launcher-switch-terminal").is_some(),
        "only Switch to terminal sits in an unsent new chat's header"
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

    // Clicking the Cloud Machine switches optimistically and connects quietly
    // in the background without ever covering the ADE canvas with a full-window
    // preparation loading screen.
    cx.simulate_click(cloud_row.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("project-preparation").is_none(),
        "ADE sidebar Cloud Machine switch must not trigger full-window loading overlay"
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

    // Clicking This Mac directly returns cleanly from the hosted Cloud Project
    // to local work (both AgentBench and the window workspace).
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac machine header");
    cx.simulate_click(this_mac.center(), Modifiers::none());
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
        cx.debug_bounds("launcher-place-livery").is_some(),
        "Cloud Machine livery tray paints optimistically on the click frame"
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
    assert!(cx.debug_bounds("launcher-place-livery").is_some());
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

    // 2. Switch back to This Mac: TextInput & draft survive AND `project-a` stays Live in pool!
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac header");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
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

    // 3. Switch back to `project-a`: 0ms HOT HIT on frame 1 (before any settle_cloud)!
    let cloud_sidebar_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a header in ADE sidebar");
    cx.simulate_click(cloud_sidebar_row.center(), Modifiers::none());
    draw(cx);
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
    cx.simulate_click(cloud_row.center(), Modifiers::none());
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
