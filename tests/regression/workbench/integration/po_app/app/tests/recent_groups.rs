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
fn three_sections_reserve_chats_and_keep_the_tail_searchable(cx: &mut TestAppContext) {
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
    assert!(
        mark(cx, &older).is_none(),
        "oldest project must not consume a fourth section"
    );
    let first = mark(cx, &many[99]).unwrap();
    assert_eq!(first.left(), mark(cx, &home).unwrap().left());
    assert_eq!(first.left(), mark(cx, &next).unwrap().left());
    assert!(mark(cx, &many[97]).is_some());
    assert!(mark(cx, &many[96]).is_none());
    let before = mark(cx, &next).unwrap();
    click(cx, &format!("agent-sidebar-group-count-local-{}", many[99]));
    assert_eq!(mark(cx, &next), Some(before));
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
    assert!(mark(cx, &older).is_none());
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
    // A continuation in the third project replaces the oldest shortcut, not
    // Chats. A second send to a previous tab still targets its actual source.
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
    assert!(mark(cx, &many[99]).is_some());
    assert!(mark(cx, &next).is_none());
    submitted(cx, &many[0]);
    assert!(mark(cx, &many[0]).unwrap().top() < mark(cx, &older).unwrap().top());
    assert!(mark(cx, &many[0]).unwrap().top() < mark(cx, &many[99]).unwrap().top());
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(older)
    );
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&home, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert!(mark(cx, &many[0]).unwrap().top() < mark(cx, &home).unwrap().top());
    submitted(cx, &home);
    assert!(mark(cx, &home).unwrap().top() < mark(cx, &many[0]).unwrap().top());
    assert!(mark(cx, &next).is_none());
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
    click(cx, &plus);
    let targeted = launcher(cx);
    assert_eq!((targeted.0, targeted.1), (original.0, original.1));
    assert_eq!(targeted.2, root.path());
    assert!(cx.debug_bounds("launcher-folder").is_some());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    cx.simulate_input("keep this draft");
    click(cx, "agent-sidebar-group-new-home");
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
fn short_windows_share_rows_and_history_handles_escape_and_arrow_keys(cx: &mut TestAppContext) {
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
        let frame = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
        groups.each_ref().map(|ids| {
            ids.iter()
                .filter(|id| {
                    let Some(mark) = bounds(cx, format!("agent-sidebar-card-mark-{id}")) else {
                        return false;
                    };
                    assert!(
                        mark.bottom() <= frame.bottom(),
                        "row below the visible list: {mark:?} {frame:?}"
                    );
                    true
                })
                .count()
        })
    };
    assert_eq!(rows(cx), [3, 3, 3]);
    cx.simulate_resize(size(px(990.), px(477.)));
    let short = rows(cx);
    assert!(
        short.iter().all(|&n| n > 0) && short.iter().sum::<usize>() < 9,
        "{short:?}"
    );
    assert!(short.iter().max().unwrap() - short.iter().min().unwrap() <= 1);
    cx.simulate_resize(size(px(1240.), px(800.)));
    assert_eq!(rows(cx), [3, 3, 3]);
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
