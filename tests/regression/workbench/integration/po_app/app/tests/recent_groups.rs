//! The actual selected-computer list, launcher and searchable history in one window.
use super::*;

fn grid(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (shell, cx) = setup_agent_view(cx);
    shell.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::ComputerGrid
                },
                cx,
            )
        })
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1240.), px(800.)));
    (shell, cx)
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let b = bounds(cx, selector.to_owned()).unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn chats_disclosure_keeps_its_slot_and_respects_reduced_motion(cx: &mut TestAppContext) {
    let (shell, cx) = grid(cx);
    let sidebar = shell.read_with(cx, |s, _| s.agent.sidebar.clone());
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        s.add_saved_session_for_test("Inbox", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let geometry = |cx: &mut VisualTestContext| {
        (
            cx.debug_bounds("agent-sidebar-group-chevron-home").unwrap(),
            cx.debug_bounds("agent-sidebar-group-label-home").unwrap(),
        )
    };
    let idle = geometry(cx);
    let rows = |cx: &mut VisualTestContext| sidebar.read_with(cx, |s, _| s.grouped_rows_for_test());
    assert_eq!(rows(cx).len(), 1);
    cx.simulate_mouse_move(idle.1.center(), None, Modifiers::none());
    draw(cx);
    assert_eq!(geometry(cx), idle);
    click(cx, "agent-sidebar-group-chevron-home");
    assert!(rows(cx).is_empty());
    assert_eq!(geometry(cx), idle);
    sidebar.read_with(cx, |s, _| assert!(!s.motion().is_running()));

    cx.update(|_, cx| cx.set_reduce_motion(false));
    let started = std::time::Instant::now();
    click(cx, "agent-sidebar-group-label-home");
    if started.elapsed() < std::time::Duration::from_millis(180) {
        sidebar.read_with(cx, |s, _| {
            assert!(s.motion().disclosure("local:home").is_some())
        });
    }
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    assert_eq!(rows(cx).len(), 1);
    assert_eq!(geometry(cx), idle);
    sidebar.read_with(cx, |s, _| assert!(!s.motion().is_running()));
}

#[gpui::test]
fn every_group_and_all_its_rows_are_scrollable_without_opening_history(cx: &mut TestAppContext) {
    let (shell, cx) = grid(cx);
    let root = tempfile::tempdir().unwrap();
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let (home, older, next, many) = sessions.update(cx, |s, cx| {
        let home = s.add_saved_session_for_test("Inbox", None);
        let older = s.add_saved_session_for_test("Archive", Some(root.path().join("aaa")));
        let next = s.add_saved_session_for_test("Desktop", Some(root.path().join("desktop")));
        let many: Vec<_> = (0..100)
            .map(|i| {
                s.add_saved_session_for_test(&format!("Note {i}"), Some(root.path().join("vault")))
            })
            .collect();
        cx.notify();
        (home, older, next, many)
    });
    cx.run_until_parked();
    draw(cx);
    let mark =
        |cx: &mut VisualTestContext, id: &str| bounds(cx, format!("agent-sidebar-card-mark-{id}"));
    let rows = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.agent.sidebar.read(cx).grouped_rows_for_test())
    };
    let all = rows(cx);
    assert_eq!(all.len(), 103);
    assert!(all.contains(&older) && all.contains(&next) && all.contains(&many[0]));
    let first = mark(cx, &many[99]).unwrap();
    assert_eq!(first.left(), mark(cx, &home).unwrap().left());
    assert!(mark(cx, &many[96]).is_some());
    assert!(
        mark(cx, &many[0]).is_none(),
        "offscreen rows stay virtualized"
    );
    let heading = format!("agent-sidebar-path-local-{}", many[99]);
    click(cx, &heading);
    assert_eq!(rows(cx).len(), 3);
    assert!(mark(cx, &older).is_some());
    click(cx, &heading);
    assert_eq!(rows(cx), all);
    click(cx, &format!("agent-sidebar-group-count-local-{}", many[99]));
    assert_eq!(rows(cx), all);
    assert!(cx.debug_bounds("agent-sidebar-history-search").is_some());
    cx.simulate_input("Note 0");
    cx.run_until_parked();
    draw(cx);
    click(cx, &format!("agent-sidebar-history-card-{}", many[0]));
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(many[0].clone())
    );
    assert!(cx.debug_bounds("agent-sidebar-history-search").is_none());
    assert_eq!(mark(cx, &many[99]), Some(first), "reading is not sending");
    assert_eq!(rows(cx), all);
    command(&shell, cx, Command::SearchSessions);
    cx.simulate_input("aaa");
    cx.run_until_parked();
    draw(cx);
    assert!(
        mark(cx, &older).is_some(),
        "search includes the entire project library"
    );
    assert!(mark(cx, &next).is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(older.clone())
    );
    // Sending promotes a group without removing the other groups.
    let bench = shell.read_with(cx, |s, _| s.agent.bench.clone());
    let submitted = |cx: &mut VisualTestContext, card: &str| {
        let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(card)[0]);
        bench.update(cx, |_, cx| {
            cx.emit(crate::features::agent_bench::AgentBenchEvent::ChatSubmitted(tab))
        });
        cx.run_until_parked();
        draw(cx);
    };
    submitted(cx, &older);
    assert!(cx.debug_bounds("agent-sidebar-search").is_none());
    assert!(mark(cx, &older).unwrap().top() < mark(cx, &home).unwrap().top());
    assert!(rows(cx).contains(&next));
    submitted(cx, &many[0]);
    assert_eq!(rows(cx)[0], many[0]);
    assert!(mark(cx, &many[0]).unwrap().top() < mark(cx, &many[99]).unwrap().top());
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(older)
    );
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&home, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(rows(cx)[0], many[0]);
    submitted(cx, &home);
    assert!(mark(cx, &home).unwrap().top() < mark(cx, &many[0]).unwrap().top());
    assert!(rows(cx).contains(&next));
}

#[gpui::test]
fn project_plus_reuses_the_place_picker_without_creating_a_chat(cx: &mut TestAppContext) {
    let (shell, cx) = grid(cx);
    let root = tempfile::tempdir().unwrap();
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let card = sessions.update(cx, |s, cx| {
        let card = s.add_saved_session_for_test("Project", Some(root.path().to_owned()));
        cx.notify();
        card
    });
    cx.run_until_parked();
    draw(cx);
    let launcher = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let bench = s.agent.bench.read(cx);
            let (_, tab) = bench.active_blank_launcher().unwrap();
            let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
            (
                tab,
                input.entity_id(),
                bench.tab_root(tab).unwrap().clone(),
                input.read(cx).text().to_string(),
            )
        })
    };
    let original = launcher(cx);
    let plus = format!("agent-sidebar-group-new-local-{card}");
    // Revealing the action must not move the label or its click target.
    let label = format!("agent-sidebar-group-label-local-{card}");
    let layout = |cx: &mut VisualTestContext| {
        (
            bounds(cx, label.clone()).unwrap(),
            bounds(cx, plus.clone()).unwrap(),
        )
    };
    let idle = layout(cx);
    for point in [idle.0.center(), idle.1.center(), point(px(640.), px(200.))] {
        cx.simulate_mouse_move(point, None, Modifiers::none());
        draw(cx);
        assert_eq!(layout(cx), idle);
    }
    click(cx, &plus);
    let targeted = launcher(cx);
    assert_eq!((targeted.0, targeted.1), (original.0, original.1));
    assert_eq!(targeted.2, root.path());
    assert!(cx.debug_bounds("launcher-folder").is_some());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    cx.simulate_input("keep this draft");
    click(cx, "agent-sidebar-rail-new-wrap-local");
    let home = launcher(cx);
    assert_eq!(home.1, original.1);
    assert_eq!(home.2, crate::platform::paths::home_dir());
    assert_eq!(home.3, "keep this draft");
    click(cx, &plus);
    assert_eq!(launcher(cx).3, home.3);
    click(cx, "launcher-folder");
    click(cx, "place-machine-local");
    let changed = launcher(cx);
    assert_eq!(changed.2, crate::platform::paths::home_dir());
    assert_eq!((changed.1, changed.3), (original.1, home.3));
    click(cx, "agent-sidebar-row-0");
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card)
    );
    click(cx, &plus);
    let returned = launcher(cx);
    assert_eq!((returned.0, returned.1), (original.0, original.1));
    assert_eq!(returned.2, root.path());
    assert_eq!(returned.3, "keep this draft");
    assert_eq!(sessions.read_with(cx, |s, _| s.rows_for_test()).len(), 1);
    assert_eq!(sessions.read_with(cx, |s, _| s.unsent_for_test()), 1);
}

#[cfg(feature = "dev-capture")]
#[gpui::test]
fn seeded_and_followup_prompts_reveal_their_own_group_not_the_last_updated_chat(
    cx: &mut TestAppContext,
) {
    use crate::features::chat_session::{UnifiedChatConversation, UnifiedChatItem};
    let (shell, cx) = grid(cx);
    let root = tempfile::tempdir().unwrap();
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let (home, project) = sessions.update(cx, |s, cx| {
        let home = s.add_saved_session_for_test("Home", None);
        let project = s.add_saved_session_for_test("Previous", Some(root.path().to_owned()));
        cx.notify();
        (home, project)
    });
    cx.run_until_parked();
    draw(cx);
    let mark = |cx: &mut VisualTestContext, id: &str| {
        bounds(cx, format!("agent-sidebar-card-mark-{id}")).unwrap()
    };
    assert!(mark(cx, &home).top() < mark(cx, &project).top());
    click(cx, &format!("agent-sidebar-path-local-{project}"));
    assert!(bounds(cx, format!("agent-sidebar-card-mark-{project}")).is_none());
    click(cx, &format!("agent-sidebar-group-new-local-{project}"));
    let bench = shell.read_with(cx, |s, _| s.agent.bench.clone());
    let (group, tab) = bench.read_with(cx, |b, _| b.active_blank_launcher().unwrap());
    let first = sessions.read_with(cx, |s, _| s.shown_for_test().unwrap());
    assert!(bounds(cx, format!("agent-sidebar-card-mark-{first}")).is_none());
    let panel = bench.update_in(cx, |b, w, cx| {
        let chat = cx.new(|cx| {
            UnifiedChatConversation::seeded_fixture_at(
                root.path().to_str().unwrap(),
                true,
                None,
                "First project send",
                w,
                cx,
            )
            .0
        });
        let item = UnifiedChatItem::new(chat.clone(), root.path().to_owned());
        assert_eq!(
            b.place(group, Some(tab), std::rc::Rc::new(item), cx),
            Some(tab)
        );
        chat
    });
    cx.run_until_parked();
    draw(cx);
    let rank = |cx: &mut VisualTestContext| {
        sessions.read_with(cx, |s, _| {
            s.library().card(&first).unwrap().sessions[0].sent_order
        })
    };
    assert_eq!(
        rank(cx),
        Some(1),
        "the launcher's first accepted prompt is a send"
    );
    assert!(mark(cx, &first).top() < mark(cx, &project).top());
    assert!(mark(cx, &project).top() < mark(cx, &home).top());
    sessions.update(cx, |s, cx| {
        s.set_card_updated_at_for_test(&home, i64::MAX);
        s.rename_card(&home, "Later background activity", cx);
    });
    draw(cx);
    assert!(mark(cx, &first).top() < mark(cx, &home).top());
    panel.update_in(cx, |p, w, cx| {
        p.controller().set_draft("Continue here".to_owned());
        p.submit(w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(rank(cx), Some(2), "a follow-up uses the same source pane");
    panel.update_in(cx, |p, w, cx| {
        p.controller().set_draft(String::new());
        p.submit(w, cx);
    });
    cx.run_until_parked();
    assert_eq!(rank(cx), Some(2), "an empty submit cannot move a group");
}

#[gpui::test]
fn short_windows_keep_the_full_list_and_optional_history_keyboard_controls(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = grid(cx);
    let root = tempfile::tempdir().unwrap();
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let groups = sessions.update(cx, |s, cx| {
        let groups = [
            None,
            Some(root.path().join("a")),
            Some(root.path().join("b")),
        ]
        .map(|folder| {
            (0..6)
                .map(|i| s.add_saved_session_for_test(&format!("Item {i}"), folder.clone()))
                .collect::<Vec<_>>()
        });
        cx.notify();
        groups
    });
    let rows = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        draw(cx);
        cx.run_until_parked();
        draw(cx);
        shell.read_with(cx, |s, cx| s.agent.sidebar.read(cx).grouped_rows_for_test())
    };
    let all = rows(cx);
    assert_eq!(all.len(), 18);
    cx.simulate_resize(size(px(990.), px(477.)));
    assert_eq!(rows(cx), all);
    cx.simulate_resize(size(px(1240.), px(800.)));
    assert_eq!(rows(cx), all);
    click(cx, "agent-sidebar-group-count-home");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-history-search").is_none());
    click(cx, "agent-sidebar-group-count-home");
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(groups[0][0].clone())
    );
}
