use super::*;
    use crate::{
        app::{Shell, bind_keys},
        documents::Intent,
        file_bench::workbench::runtime::Runtime,
        workspace::{Workspace, testing::Memory},
    };
    use core::prelude::v1::test;
    use std::sync::Arc;

    fn setup_shell(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            bind_keys(cx);
            crate::ui::input::bind_keys(cx);
            crate::file_bench::engines::view::bind_keys(cx);
            crate::file_bench::viewers::csv::bind_keys(cx);
            crate::file_bench::host::bind_keys(cx);
        });
        let mut content = None;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| Shell::new(w, cx));
            content = Some(view.clone());
            gpui_kit::base::Root::new(view, w, cx)
        });
        let view = content.unwrap();
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        (view, cx)
    }

    fn settle(
        view: &Entity<Shell>,
        cx: &mut VisualTestContext,
        ready: impl Fn(&Shell, &App) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            view.update_in(cx, |s, w, cx| s.receive(w, cx));
            cx.run_until_parked();
            if view.read_with(cx, |s, cx| ready(s, cx)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "shell did not settle");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }

    #[gpui::test]
    fn dp05_hosted_conflict_renders_four_exits_and_compare_modal_and_keep_mine(
        cx: &mut TestAppContext,
    ) {
        let memory = Arc::new(Memory::new("memory://actor/project/"));
        let ws = Workspace::from_provider(memory.clone()).unwrap();
        let (view, cx) = setup_shell(cx);
        view.update_in(cx, |s, w, cx| {
            s.session.project.update(cx, |p, _| {
                p.record.fixture = false;
                p.home = false;
            });
            s.session.docs.update(cx, |d, _| {
                let mut rt = Runtime::default();
                rt.workspace = Some(ws);
                d.replace(rt);
                d.begin(Intent::OpenFile("note.md".into()));
            });
            s.receive(w, cx);
        });
        settle(&view, cx, |s, cx| s.files(cx).opened().is_some());

        // Remote changes while user types locally and saves -> overlapping Cloud conflict!
        *memory.text.lock().unwrap() = "remote version\n".into();
        cx.simulate_input("my draft ");
        view.update_in(cx, |s, w, cx| s.command(Command::Save, w, cx));
        settle(&view, cx, |s, cx| s.files(cx).cloud_conflict());

        // Verify EditorArea::notices builds the 4-exit notice cleanly.
        view.read_with(cx, |s, cx| {
            let rect = crate::geometry::Rect::new(0., 38., 800., 560.);
            assert!(s.editor.read(cx).notices(rect, 0., cx).is_some());
        });

        // Exit 1: Compare opens the read-only conflict comparison dialog.
        view.update_in(cx, |s, w, cx| {
            s.command(Command::CompareCloudConflict, w, cx);
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        view.read_with(cx, |s, cx| {
            assert!(s.editor.read(cx).comparing_conflict);
            assert!(s.editor.read(cx).conflict_comparison_dialog(cx).is_some());
        });

        // Exit 2: Keep Mine closes comparison, rebases onto remote, and writes local draft!
        view.update_in(cx, |s, w, cx| {
            s.command(Command::KeepLocalCloudDraft, w, cx);
        });
        settle(&view, cx, |s, cx| {
            !s.files(cx).cloud_conflict() && !s.files(cx).saving()
        });
        view.read_with(cx, |s, cx| {
            assert!(!s.editor.read(cx).comparing_conflict);
        });
        assert!(memory.text.lock().unwrap().contains("my draft "));
    }

    #[gpui::test]
    fn dp04_and_dp31_local_overwrite_undo_and_mixed_line_ending_normalize_in_shell(
        cx: &mut TestAppContext,
    ) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("mixed.md"), b"one\r\ntwo\nthree\r").unwrap();
        std::fs::write(folder.path().join("note.md"), b"alpha\nbeta\n").unwrap();
        let (view, cx) = setup_shell(cx);
        view.update(cx, |s, cx| {
            s.session.project.update(cx, |p, _| {
                p.record.fixture = false;
                p.home = false;
            });
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(folder.path().into())));
        });
        settle(&view, cx, |s, cx| s.files(cx).state().is_some());

        // 1. DP-31: Mixed line endings open read-only with banner; NormalizeLineEndings thaws & writes.
        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile("mixed.md".into())));
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("mixed.md"))
        });
        assert!(cx.debug_bounds("document-readonly-banner").is_some());
        assert!(cx.debug_bounds("normalize-line-endings-button").is_some());
        view.update(cx, |s, cx| {
            let id = s.files(cx).document.as_ref().unwrap().id.clone();
            let front = s.editor.read(cx).front.clone();
            front.update(cx, |_, cx| {
                cx.emit(ClientMessage::NormalizeLineEndings { id });
            });
        });
        cx.run_until_parked();
        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.flush_pending_auto_save());
        });
        settle(&view, cx, |s, cx| !s.files(cx).saving());
        assert!(cx.debug_bounds("document-readonly-banner").is_none());
        assert_eq!(
            std::fs::read(folder.path().join("mixed.md")).unwrap(),
            b"one\ntwo\nthree\n"
        );
        // TODO-48: ReferencesChanged refreshes open hosts cleanly without panicking or dropping state.
        view.update_in(cx, |s, w, cx| {
            s.explorer_session_event(
                &crate::app::explorer::SessionEvent::ReferencesChanged,
                w,
                cx,
            );
        });

        // 2. DP-04: Overlapping disk overwrite surfaces neutral notice and Command::Undo restores local draft.
        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile("note.md".into())));
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("note.md"))
        });
        cx.simulate_input("MINE ");
        std::fs::write(folder.path().join("note.md"), "DISK\nbeta\n").unwrap();
        view.update_in(cx, |s, w, cx| {
            s.command(Command::Save, w, cx);
        });
        settle(&view, cx, |s, cx| {
            s.files(cx).local_overwrite_notice.is_some()
        });
        view.update_in(cx, |s, w, cx| {
            s.command(Command::Undo, w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, cx| {
            assert!(s.files(cx).local_overwrite_notice.is_none());
            assert!(
                s.editor
                    .read(cx)
                    .front
                    .read(cx)
                    .text(cx)
                    .unwrap_or_default()
                    .contains("MINE ")
            );
        });
    }

    #[gpui::test]
    fn wb21_external_finder_drop_prompts_and_executes_copy_to_workspace_and_open_file_window(
        cx: &mut TestAppContext,
    ) {
        use crate::file_bench::workbench::layout::{Direction, Placement};
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("inside.md"), "inside\n").unwrap();
        let ext_a = outside.path().join("external_a.md");
        let ext_b = outside.path().join("external_b.md");
        std::fs::write(&ext_a, "outside alpha\n").unwrap();
        std::fs::write(&ext_b, "outside beta\n").unwrap();

        let (view, cx) = setup_shell(cx);
        view.update(cx, |s, cx| {
            s.session.project.update(cx, |p, _| {
                p.record.fixture = false;
                p.home = false;
            });
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(folder.path().into())));
        });
        settle(&view, cx, |s, cx| s.files(cx).state().is_some());

        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile("inside.md".into())));
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("inside.md"))
        });

        let active_pane = view.read_with(cx, |s, cx| {
            s.files(cx).state().unwrap().layout.active.clone()
        });

        // 1. Drop outside file `external_a.md` -> opens WB-21 delivery prompt dialog.
        view.update(cx, |s, cx| {
            let paths = ExternalPaths(vec![ext_a.clone()].into());
            let handled = s.editor.update(cx, |e, cx| {
                e.handle_external_paths_drop(
                    &paths,
                    &active_pane,
                    Some((Direction::Horizontal, Placement::Second)),
                    cx,
                )
            });
            assert!(handled);
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        view.read_with(cx, |s, cx| {
            assert!(s.editor.read(cx).pending_external_drop.is_some());
            assert!(s.editor.read(cx).external_drop_dialog(cx).is_some());
        });
        assert!(cx.debug_bounds("external-file-drop-body").is_some());

        // Choice A: "Copy to Workspace" imports into workspace root and opens in pane!
        view.update_in(cx, |s, w, cx| {
            s.editor.update(cx, |e, cx| {
                e.confirm_external_drop_copy_to_workspace(w, cx);
            });
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("external_a.md"))
        });
        assert_eq!(
            std::fs::read_to_string(folder.path().join("external_a.md")).unwrap(),
            "outside alpha\n"
        );
        view.read_with(cx, |s, cx| {
            assert!(s.editor.read(cx).pending_external_drop.is_none());
        });

        // Copying the same file again fails: a dismissible drop notice.
        view.update_in(cx, |s, w, cx| {
            let paths = ExternalPaths(vec![ext_a.clone()].into());
            s.editor.update(cx, |e, cx| {
                assert!(e.handle_external_paths_drop(&paths, &active_pane, None, cx));
                e.confirm_external_drop_copy_to_workspace(w, cx);
            });
        });
        view.read_with(cx, |s, cx| {
            assert_eq!(
                s.editor.read(cx).drop_failure,
                Some("workspace.drag.exportFailed")
            );
        });

        // 2. Drop outside file `external_b.md` -> Choice B: "Open in File Window".
        let initial_windows = cx.read(|app| app.windows().len());
        view.update(cx, |s, cx| {
            let paths = ExternalPaths(vec![ext_b.clone()].into());
            let handled = s.editor.update(cx, |e, cx| {
                e.handle_external_paths_drop(
                    &paths,
                    &active_pane,
                    Some((Direction::Horizontal, Placement::Second)),
                    cx,
                )
            });
            assert!(handled);
        });
        view.update(cx, |s, cx| {
            s.editor.update(cx, |e, cx| {
                e.confirm_external_drop_open_file_window(cx);
            });
        });
        cx.run_until_parked();
        assert!(!folder.path().join("external_b.md").exists());
        assert_eq!(cx.read(|app| app.windows().len()), initial_windows + 1);
    }

    /// The backlinks pill over a Markdown document lists the documents that
    /// link to it; choosing one opens it with the caret at the link.
    #[gpui::test]
    fn choosing_a_backlink_opens_the_linking_document_at_the_link(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let source = "# B\n\nIntro.\n\nSee [[Spec]] here.\n";
        std::fs::write(folder.path().join("Spec.md"), "# Spec\n").unwrap();
        std::fs::create_dir(folder.path().join("notes")).unwrap();
        std::fs::write(folder.path().join("notes/b.md"), source).unwrap();
        let (view, cx) = setup_shell(cx);
        view.update(cx, |s, cx| {
            s.session.project.update(cx, |p, _| {
                p.record.fixture = false;
                p.home = false;
            });
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(folder.path().into())));
        });
        settle(&view, cx, |s, cx| s.files(cx).state().is_some());
        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile("Spec.md".into())));
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("Spec.md"))
        });
        let slot = view.read_with(cx, |s, cx| s.session.docs.read(cx).active_slot());
        let pill: &'static str = format!("editor-backlinks-{slot}").leak();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.debug_bounds(pill).is_none() {
            assert!(std::time::Instant::now() < deadline, "no backlinks pill");
            settle(&view, cx, |_, _| true);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let bounds = cx.debug_bounds(pill).unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&view, cx, |_, _| true);
        let row = cx
            .debug_bounds("backlink:notes/b.md:L5")
            .expect("the linking line is listed");
        cx.simulate_click(row.center(), Modifiers::default());
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .opened()
                .is_some_and(|(_, p)| p == std::path::Path::new("notes/b.md"))
        });
        let link = source.find("[[Spec]]").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let selection = view.read_with(cx, |s, cx| {
                s.editor
                    .read(cx)
                    .front
                    .read(cx)
                    .view_state(cx)
                    .and_then(|v| v.selection)
            });
            if selection == Some((link, link)) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "caret at {selection:?}");
            settle(&view, cx, |_, _| true);
        }
    }

    /// Back and Forward between two documents: open A, follow a link to B,
    /// go back to A where its caret was, forward to B where it was left,
    /// and back again once A's tab was closed. The Header's arrows are
    /// dimmed (and do nothing) while there is nothing that way.
    #[gpui::test]
    fn back_and_forward_return_to_each_document_where_it_was_left(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let a: String = (0..80).map(|i| format!("Line {i} of A, see [[b]].\n\n")).collect();
        let b: String = (0..40).map(|i| format!("Line {i} of B.\n\n")).collect();
        std::fs::write(folder.path().join("a.md"), &a).unwrap();
        std::fs::write(folder.path().join("b.md"), &b).unwrap();
        let (view, cx) = setup_shell(cx);
        view.update(cx, |s, cx| {
            s.session.project.update(cx, |p, _| {
                p.record.fixture = false;
                p.home = false;
            });
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(folder.path().into())));
        });
        settle(&view, cx, |s, cx| s.files(cx).state().is_some());
        let shows = |name: &'static str| {
            move |s: &Shell, cx: &App| {
                s.files(cx)
                    .opened()
                    .is_some_and(|(_, p)| p == std::path::Path::new(name))
            }
        };
        let history = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
            view.read_with(cx, |s, cx| s.editor.read(cx).history_available(cx))
        };
        let caret = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
            view.read_with(cx, |s, cx| {
                s.editor
                    .read(cx)
                    .front
                    .read(cx)
                    .view_state(cx)
                    .and_then(|v| v.selection)
            })
        };
        let click = |selector: &'static str, cx: &mut VisualTestContext| {
            let bounds = cx.debug_bounds(selector).expect(selector);
            cx.simulate_click(bounds.center(), Modifiers::default());
        };
        view.update(cx, |s, cx| {
            s.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile("a.md".into())));
        });
        settle(&view, cx, shows("a.md"));
        assert_eq!(history(&view, cx), (false, false));
        // A disabled arrow does nothing.
        click("history-back", cx);
        settle(&view, cx, shows("a.md"));

        // The caret at A's end, then a link to B followed from A.
        cx.simulate_keystrokes("secondary-down");
        let in_a = caret(&view, cx).filter(|s| s.0 > 0).expect("caret in A");
        view.update(cx, |s, cx| {
            let slot = s.session.docs.read(cx).active_slot();
            s.session.docs.update(cx, |d, _| {
                d.client_for(
                    slot,
                    crate::documents::ClientMessage::OpenPaths {
                        paths: vec!["b.md".into()],
                    },
                )
            });
        });
        settle(&view, cx, shows("b.md"));
        settle(&view, cx, |s, cx| s.editor.read(cx).history_available(cx) == (true, false));
        cx.simulate_keystrokes("secondary-down");
        let in_b = caret(&view, cx).filter(|s| s.0 > 0).expect("caret in B");
        assert_ne!(in_a, in_b);

        // Back with the Header's arrow: A, where its caret was.
        click("history-back", cx);
        settle(&view, cx, shows("a.md"));
        assert_eq!(caret(&view, cx), Some(in_a));
        assert_eq!(history(&view, cx), (false, true));

        // Forward with the platform's chord: B, where it was left.
        let conventions = crate::platform::conventions::Conventions::current();
        cx.simulate_keystrokes(conventions.navigate_forward_key);
        settle(&view, cx, shows("b.md"));
        settle(&view, cx, |s, cx| {
            s.editor
                .read(cx)
                .front
                .read(cx)
                .view_state(cx)
                .and_then(|v| v.selection)
                == Some(in_b)
        });
        assert_eq!(history(&view, cx), (true, false));
        // A disabled Forward does nothing.
        click("history-forward", cx);
        settle(&view, cx, shows("b.md"));

        // A's tab closed: Back reopens it where it was left.
        view.update(cx, |s, cx| {
            s.session.docs.update(cx, |d, _| {
                let key = d
                    .state()
                    .unwrap()
                    .catalog
                    .editors
                    .iter()
                    .find(|e| e.label == "a.md")
                    .unwrap()
                    .id
                    .clone();
                let wake = d.wake().clone();
                d.close_editor_key(&key, &wake);
            });
        });
        settle(&view, cx, |s, cx| {
            s.files(cx)
                .state()
                .is_some_and(|st| st.catalog.editors.iter().all(|e| e.label != "a.md"))
        });
        assert_eq!(history(&view, cx), (true, false));
        cx.simulate_keystrokes(conventions.navigate_back_key);
        settle(&view, cx, shows("a.md"));
        settle(&view, cx, |s, cx| {
            s.editor
                .read(cx)
                .front
                .read(cx)
                .view_state(cx)
                .and_then(|v| v.selection)
                == Some(in_a)
        });
        // Going back recorded nothing: B is still ahead.
        assert_eq!(history(&view, cx), (false, true));
        view.update_in(cx, |s, w, cx| s.command(Command::NavigateForward, w, cx));
        settle(&view, cx, shows("b.md"));
    }
