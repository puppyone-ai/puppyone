use super::*;
use core::prelude::v1::test;
use std::{cell::Cell, rc::Rc};

#[test]
fn a_session_is_titled_by_its_folder() {
    use std::path::Path;
    assert_eq!(path_label(Path::new("/Users/me/project/")), "project");
    assert_eq!(path_label(Path::new("/Users/me/project")), "project");
    assert_eq!(path_label(Path::new("C:\\work\\site\\")), "site");
    assert_eq!(path_label(Path::new("/")), "/");
    assert_eq!(path_label(Path::new("")), "—");
}

#[test]
fn cells_follow_ghostty_for_menlo_at_one_and_two_device_pixels() {
    // Menlo 13px: "W" advances 7.8267; ascent 12.0669, descent 3.0659.
    // Ghostty and Rex draw it in 8 × 15 cells (16 × 30 device pixels).
    assert_eq!(
        cell_metrics(7.82666, 12.066895, 3.065918, 2.),
        (8., 15., 12.)
    );
    assert_eq!(
        cell_metrics(7.82666, 12.066895, 3.065918, 1.),
        (8., 15., 12.)
    );
}

/// In the ADE View a terminal sits on the editor's canvas; in the IDE View
/// it keeps the right sidebar's grey.
#[test]
fn an_ade_terminal_sits_on_the_editor_canvas() {
    for dark in [false, true] {
        let ide = crate::theme::pack_theme("default-neutral", dark);
        let ade = ide.with_agent_stage(true);
        assert_eq!(ground(&ade), ade.canvas, "dark: {dark}");
        assert_eq!(ground(&ide), ide.terminal_bg, "dark: {dark}");
    }
    let ide = crate::theme::pack_theme("default-neutral", false);
    assert_ne!(ground(&ide), ide.canvas);
}

#[test]
fn the_grid_fits_inside_the_session_padding_like_fit_addon() {
    let grid = Grid {
        cell_w: 7.5,
        cell_h: 18.5,
        ..Grid::default()
    };
    // 420 − 16 left − 14 scrollbar = 390 → 52 columns; 464 − 30 → 23 rows.
    use po_ui_templates::surface::{Region, Slot};
    let default = crate::features::ui_templates::official();
    let frame = &default
        .root(Region::Terminal)
        .find(Slot::TerminalGrid)
        .unwrap()
        .paint;
    let width = 420. - f32::from(frame.horizontal_inset());
    let height = 464. - f32::from(frame.vertical_inset());
    assert_eq!(fit(width, height, &grid), (23, 52));
    assert_eq!(fit(420., 464., &grid), (25, 54), "zero padding");
    assert_eq!(fit(10., 10., &grid), (1, 2), "FitAddon's minimum");
}

#[test]
fn the_thumb_tracks_the_scrollback_offset() {
    let lane = (100., 400.);
    assert_eq!(thumb(lane, 20, 0, 0), None, "nothing to scroll");
    // 20 rows over 80 lines: a 100px thumb at the bottom, then the top.
    assert_eq!(thumb(lane, 20, 60, 0), Some((400., 100.)));
    assert_eq!(thumb(lane, 20, 60, 60), Some((100., 100.)));
    assert_eq!(thumb(lane, 20, 60, 30), Some((250., 100.)));
    // Long scrollback keeps the minimum slider.
    assert_eq!(thumb(lane, 20, 6000, 0).unwrap().1, THUMB_MIN);
}

#[gpui::test]
fn a_click_on_a_link_opens_it_and_a_selection_does_not(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        TerminalView::assemble(Terminal::disconnected_for_test(), false, false, cx)
    });
    view.update(cx, |s, cx| {
        s.parser
            .process(b"see https://example.com/x now\r\nhttps://example.org/y\r\n");
        cx.notify();
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let (origin, grid) = view.read_with(cx, |s, _| (s.bounds.origin, s.grid.clone()));
    // Hit testing, IME and selection use the canvas origin inside the frame.
    assert_eq!(origin.x, px(16.));
    assert_eq!(origin.y, px(14.));
    let at = |row: f32, col: f32| {
        origin + point(px((col + 0.5) * grid.cell_w), px((row + 0.5) * grid.cell_h))
    };
    // Hovering underlines the link and points.
    cx.simulate_mouse_move(at(0., 6.), None, Modifiers::none());
    view.read_with(cx, |s, _| {
        assert_eq!(
            s.hover_link.as_ref().map(|l| l.url.as_str()),
            Some("https://example.com/x")
        )
    });
    // A drag across the second link selects it instead of opening it.
    cx.simulate_mouse_down(at(1., 0.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(1., 8.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(1., 8.), MouseButton::Left, Modifiers::none());
    assert_eq!(cx.opened_url(), None);
    cx.simulate_mouse_down(at(0., 6.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(0., 6.), MouseButton::Left, Modifiers::none());
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/x"));
}
#[gpui::test]
fn native_pointer_selection_copy_and_shift_override(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = TerminalView::assemble(Terminal::disconnected_for_test(), false, false, cx);
        view.parser = vt100::Parser::new(24, 80, 10);
        view.shell = "/bin/zsh".into();
        view
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    // A drop on an exited session, or from a workspace without local
    // paths, is refused with the product notice.
    view.update_in(cx, |s, w, cx| {
        s.insert_paths(Some(vec!["/tmp/a.md".into()]), w, cx);
        assert!(s.drop_failed);
        s.drop_failed = false;
        s.insert_paths(None, w, cx);
        assert!(s.drop_failed);
        s.drop_failed = false;
    });
    let origin = view.update(cx, |s, cx| {
        s.parser.process(b"hello world");
        cx.notify();
        s.bounds.origin
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let cell_w = view.read_with(cx, |s, _| s.grid.cell_w);
    let start = origin + point(px(0.), px(4.));
    let end = start + point(px(5. * cell_w), px(0.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("secondary-c");
    cx.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("hello")
        )
    });
    view.update(cx, |s, cx| {
        s.parser.process(b"\x1b[?1002h\x1b[?1006h");
        cx.notify();
    });
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    cx.simulate_mouse_down(end, MouseButton::Left, shift);
    cx.simulate_mouse_move(start, MouseButton::Left, shift);
    cx.simulate_mouse_up(start, MouseButton::Left, shift);
    view.update(cx, |s, _| {
        assert_eq!(s.selection.unwrap().text(&mut s.parser), "hello");
        assert_eq!(s.mouse_button, None);
        assert!(!s.selecting);
        assert!(
            s.failure.is_none(),
            "selection must not write to the disconnected PTY"
        );
    });
}

/// `resolveResourceReferences`: entries resolve through the workspace
/// they were dragged from, never by joining the receiver's root; a
/// workspace without local files refuses rather than guessing a path.
#[test]
fn dragged_entries_resolve_through_their_own_workspace() {
    let source = tempfile::tempdir().unwrap();
    let receiver = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("README.md"), "b").unwrap();
    let drag = |workspace| crate::ui::resource_drag::ResourceDrag {
        single_file: true,
        paths: vec![std::path::PathBuf::from("README.md")],
        label: "README.md".into(),
        workspace,
        native: std::rc::Rc::new(std::cell::Cell::new(false)),
    };
    let local = drag(Some(
        crate::workspace::Workspace::open(source.path()).unwrap(),
    ));
    let resolved = local.local_paths().unwrap();
    assert_eq!(
        resolved,
        [crate::platform::paths::canonical_user_path(source.path())
            .unwrap()
            .join("README.md")]
    );
    assert!(!resolved[0].starts_with(receiver.path()));
    let hosted = drag(Some(
        crate::workspace::Workspace::from_provider(std::sync::Arc::new(
            crate::workspace::testing::Memory::new("memory://cloud/project/"),
        ))
        .unwrap(),
    ));
    assert_eq!(hosted.local_paths(), None);
    assert_eq!(drag(None).local_paths(), None);
}

/// `uses product selection pairs and dims a retained terminal on window
/// blur`: the focused terminal of the focused window selects with the
/// active pair; a blurred window, or another focus, dims it and redraws.
#[gpui::test]
fn a_selection_dims_when_its_terminal_or_window_loses_focus(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        TerminalView::start(|wake| Terminal::bridged(wake).0, false, window, cx)
    });
    let paint = |cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| {
            let t = cx.palette();
            let paint = s.selection_paint(&t, w);
            assert!(paint == t.terminal_selection || paint == t.terminal_selection_inactive);
            paint == t.terminal_selection
        })
    };
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    };
    cx.update(|w, _| w.activate_window());
    draw(cx);
    view.update_in(cx, |s, w, cx| w.focus(&s.focus, cx));
    draw(cx);
    assert!(
        paint(cx),
        "the focused terminal selects with the active pair"
    );
    let notified = Rc::new(Cell::new(0));
    let _watch = cx.update(|_, cx| {
        let notified = notified.clone();
        cx.observe(&view, move |_, _| notified.set(notified.get() + 1))
    });
    cx.deactivate_window();
    assert!(notified.get() > 0, "a blurred window redraws its terminal");
    assert!(!paint(cx), "a blurred window dims the selection");
    cx.update(|w, _| w.activate_window());
    draw(cx);
    assert!(paint(cx));
    cx.update(|w, cx| w.blur(cx));
    draw(cx);
    assert!(!paint(cx), "another focus dims the selection");
}

/// `resolves the owning repo before dropping into a presented non-focused
/// pane`: entries dragged from another workspace resolve through their own
/// folder, reach the session as shell words, and focus the terminal.
#[gpui::test]
fn a_drop_into_an_unfocused_terminal_types_its_own_paths_and_focuses_it(cx: &mut TestAppContext) {
    use crate::platform::terminal::Request;
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("folder")).unwrap();
    std::fs::write(source.path().join("folder/file name.md"), "b").unwrap();
    let bridge = Rc::new(std::cell::RefCell::new(None));
    let (view, cx) = cx.add_window_view({
        let bridge = bridge.clone();
        move |window, cx| {
            TerminalView::start(
                move |wake| {
                    let (terminal, far) = Terminal::bridged(wake);
                    *bridge.borrow_mut() = Some(far);
                    terminal
                },
                false,
                window,
                cx,
            )
        }
    });
    let bridge = bridge.borrow_mut().take().unwrap();
    bridge.outlet.send(Event::Started {
        input_shell: "/bin/zsh".into(),
    });
    cx.update(|w, cx| {
        w.activate_window();
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    let drag = crate::ui::resource_drag::ResourceDrag {
        single_file: true,
        paths: vec![PathBuf::from("folder/file name.md")],
        label: "file name.md".into(),
        workspace: Some(crate::workspace::Workspace::open(source.path()).unwrap()),
        native: Rc::new(Cell::new(false)),
    };
    view.update_in(cx, |s, w, cx| {
        assert!(!s.focus.is_focused(w));
        s.insert_paths(drag.local_paths(), w, cx);
        assert!(s.focus.is_focused(w));
    });
    let typed: Vec<Vec<u8>> = bridge
        .requests
        .try_iter()
        .filter_map(|r| match r {
            Request::Input(bytes) => Some(bytes),
            Request::Resize(..) => None,
        })
        .collect();
    let file = crate::platform::paths::canonical_user_path(source.path())
        .unwrap()
        .join("folder/file name.md");
    assert_eq!(typed, [format!("'{}'", file.display()).into_bytes()]);
}

/// An ended session starts again in place: a new process in the same view,
/// below what the screen already shows, the way to restart it named there.
#[gpui::test]
fn an_ended_session_starts_again_in_place(cx: &mut TestAppContext) {
    let bridges = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (view, cx) = cx.add_window_view({
        let bridges = bridges.clone();
        move |window, cx| {
            TerminalView::start_relaunchable(
                Rc::new(move |wake| {
                    let (terminal, far) = Terminal::bridged(wake);
                    bridges.borrow_mut().push(far);
                    terminal
                }),
                false,
                window,
                cx,
            )
        }
    });
    let started = Event::Started {
        input_shell: "/bin/zsh".into(),
    };
    bridges.borrow()[0].outlet.send(started);
    bridges.borrow()[0].outlet.send(Event::Exit(0));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(!s.running);
        assert!(s.can_restart());
        assert_eq!(s.status(), SessionStatus::Exited);
        assert!(
            s.screen_text()
                .contains(crate::localization::t("puppytwo.terminal.restartHint")),
            "{}",
            s.screen_text()
        );
    });
    assert!(view.update(cx, |s, cx| s.restart(cx)));
    assert_eq!(bridges.borrow().len(), 2, "a new process");
    view.read_with(cx, |s, _| {
        assert!(s.running && !s.can_restart());
        assert_ne!(s.status(), SessionStatus::Exited);
    });
}
