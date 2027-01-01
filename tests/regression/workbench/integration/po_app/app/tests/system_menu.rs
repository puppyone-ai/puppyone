//! The menu of the system's menu bar: what it lists comes from the windows,
//! and choosing something there opens it in one of them.
use super::sidebar_computers::seven_computers;
use super::*;
use crate::app::{
    background::{
        Chat,
        overview::{from_windows, without_windows},
        visit::{Target, visit},
    },
    right_sidebar::Look,
    sessions::{Machine, Mark},
};
use crate::features::settings::ComputersPanel;
use crate::platform::tray::DeviceAction;

fn computers(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = seven_computers(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.cloud_computer_screen = true;
                    p.experimental.computers_panel = ComputersPanel::OnePage;
                },
                cx,
            )
        });
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    (view, cx)
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    draw(cx);
}

fn choose(cx: &mut VisualTestContext, target: Target) {
    cx.update(|_, cx| cx.defer(|cx| visit(target, cx)));
    settle(cx);
}

fn cloud_chat(view: &Entity<Shell>, cx: &mut VisualTestContext, mark: Mark) -> String {
    let card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.insert_saved_cloud_for_test("project-2", "run-1", "Send mail");
            sessions.mark_for_test(&card, mark);
            cx.notify();
            card
        })
    });
    settle(cx);
    card
}

fn shown(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<String> {
    view.read_with(cx, |s, cx| {
        s.agent.sessions.read(cx).shown().map(str::to_owned)
    })
}

fn chat(card: &str) -> Target {
    Target::Chat {
        card: card.into(),
        thread: None,
    }
}

fn look(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<Look> {
    view.read_with(cx, |s, cx| {
        let side = s.sidebar.read(cx);
        side.open(cx).then(|| side.look(cx)).flatten()
    })
}

#[gpui::test]
fn it_lists_the_sidebars_computers_and_only_chats_with_news(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let quiet = cx.update(|_, cx| from_windows(cx)).unwrap();
    assert!(quiet.chats.is_empty(), "{:?}", quiet.chats);
    let card = cloud_chat(&view, cx, Mark::Waiting);
    let (local, terminal) = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let local = sessions.add_saved_session_for_test("Release notes", None);
            sessions.mark_for_test(&local, Mark::Unread);
            sessions.add_saved_session_for_test("Nothing new", None);
            let terminal = sessions.add_saved_session_for_test("Server", None);
            sessions.mark_for_test(&terminal, Mark::Running);
            sessions.make_terminal_for_test(&terminal);
            cx.notify();
            (local, terminal)
        })
    });
    settle(cx);
    let overview = cx.update(|_, cx| from_windows(cx)).unwrap();
    let find = |card: &str| -> &Chat {
        let found = overview.chats.iter().find(|c| c.card == card);
        found.unwrap_or_else(|| panic!("missing {card}: {:?}", overview.chats))
    };
    assert_eq!(overview.chats.len(), 2, "{:?}", overview.chats);
    let waiting = find(&card);
    assert_eq!(waiting.title, "Send mail");
    assert_eq!(waiting.place, "Design Studio 2");
    assert_eq!(waiting.mark, Mark::Waiting);
    assert_eq!(waiting.thread.as_deref(), Some("run-1"));
    assert_eq!(find(&local).agent.as_deref(), Some("codex"));
    assert!(
        !overview.chats.iter().any(|c| c.card == terminal),
        "a server left running is nobody's work"
    );
    // The same computers in the same order as the sidebar.
    let keys: Vec<_> = overview.devices.iter().map(|d| d.key.clone()).collect();
    let sidebar = view.read_with(cx, |s, cx| {
        let computers = s.agent.sidebar.read(cx).computers(cx);
        computers.into_iter().map(|c| c.key).collect::<Vec<_>>()
    });
    assert_eq!(keys, sidebar);
    assert_eq!(keys.len(), 7);
    assert!(!overview.devices[0].screen && overview.devices[1].screen);
}

#[gpui::test]
fn a_chat_opens_from_the_files_view_and_from_under_settings(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let card = cloud_chat(&view, cx, Mark::Waiting);
    let before = shown(&view, cx);
    assert_ne!(before.as_deref(), Some(card.as_str()));
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    command(&view, cx, Command::Settings);
    settle(cx);
    choose(cx, chat(&card));
    assert_eq!(shown(&view, cx).as_deref(), Some(card.as_str()));
    view.read_with(cx, |s, cx| {
        assert!(s.is_agent_view(cx));
        assert!(!s.modal(cx));
    });
}

#[gpui::test]
fn a_question_keeps_the_window_until_it_is_answered(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let card = cloud_chat(&view, cx, Mark::Unread);
    let before = shown(&view, cx);
    view.update(cx, |s, cx| s.open_modal(Modal::ConfirmQuit, cx));
    choose(cx, chat(&card));
    assert_eq!(shown(&view, cx), before);
    view.read_with(cx, |s, cx| assert!(s.modal(cx)));
    cx.executor().advance_clock(std::time::Duration::from_secs(20));
    command(&view, cx, Command::CancelProcessQuit);
    settle(cx);
    assert_eq!(shown(&view, cx), before, "an old choice does not come back");
}

#[gpui::test]
fn a_computer_opens_on_the_right_and_leaves_the_chat(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let before = shown(&view, cx);
    let device = |action| Target::Device("project-2".into(), action);
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    choose(cx, device(DeviceAction::Screen));
    assert_eq!(look(&view, cx), Some(Look::Screen(Machine::cloud("project-2"))));
    assert_eq!(shown(&view, cx), before);
    choose(cx, Target::Device("local".into(), DeviceAction::Files));
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(shown(&view, cx), before);
    choose(cx, device(DeviceAction::NewChat));
    view.read_with(cx, |s, cx| {
        let sessions = s.agent.sessions.read(cx);
        assert_eq!(sessions.active_machine(), Machine::cloud("project-2"));
    });
}

#[gpui::test]
fn settings_stay_open_when_chosen_again(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    for _ in 0..2 {
        choose(cx, Target::Settings);
        view.read_with(cx, |s, cx| {
            assert_eq!(s.dialogs.read(cx).task(), Some(Task::Settings));
        });
    }
}

#[gpui::test]
fn the_window_that_knows_a_chat_opens_it(cx: &mut TestAppContext) {
    let (first, vcx) = computers(cx);
    let thread = || Some((Machine::Local, "thread-Release notes".to_owned()));
    let mine = first.update(vcx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.add_saved_session_for_test("Release notes", None);
            sessions.mark_for_test(&card, Mark::Unread);
            cx.notify();
            card
        })
    });
    settle(vcx);
    let before = shown(&first, vcx);
    let mut second = None;
    let (_, vcx2) = cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| files_shell(w, cx));
        second = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let second = second.unwrap();
    settle(vcx2);
    let theirs = second.update(vcx2, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.add_saved_session_for_test("Only here", None);
            sessions.mark_for_test(&card, Mark::Running);
            cx.notify();
            card
        })
    });
    settle(vcx2);
    vcx2.update(|_, cx| {
        let mut cards: Vec<_> = from_windows(cx).unwrap().chats;
        cards.sort_by(|a, b| a.title.cmp(&b.title));
        let cards: Vec<_> = cards.into_iter().map(|c| c.card).collect();
        assert_eq!(cards, [theirs.clone(), mine.clone()]);
    });
    choose(vcx2, chat(&theirs));
    assert_eq!(shown(&second, vcx2).as_deref(), Some(theirs.as_str()));
    assert_eq!(shown(&first, vcx2), before);
    // A card is one window's own. The conversation is the same everywhere.
    choose(
        vcx2,
        Target::Chat {
            card: "a card of a closed window".into(),
            thread: thread(),
        },
    );
    assert_eq!(shown(&first, vcx2).as_deref(), Some(mine.as_str()));
}

#[gpui::test]
fn a_new_window_opens_the_chat_once_it_has_read_it(cx: &mut TestAppContext) {
    let (view, vcx) = setup(cx);
    vcx.update(|window, _| window.remove_window());
    drop(view);
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(windows::projects(cx).is_empty());
        assert_eq!(from_windows(cx), None);
        visit(
            Target::Chat {
                card: "gone".into(),
                thread: Some((Machine::Local, "thread-Late".into())),
            },
            cx,
        );
    });
    cx.run_until_parked();
    let (_, shell) = cx.update(|cx| windows::projects(cx).remove(0));
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let card = sessions.update(cx, |s, cx| {
        let card = s.add_saved_session_for_test("Late", None);
        cx.notify();
        card
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| assert_eq!(s.shown(), Some(card.as_str())));
    cx.update(|cx| assert_eq!(windows::projects(cx).len(), 1));
}

#[gpui::test]
fn closed_windows_leave_what_is_unread_and_not_what_was_running(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let unread = cloud_chat(&view, cx, Mark::Unread);
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let running = sessions.add_saved_session_for_test("Stopped with it", None);
            sessions.mark_for_test(&running, Mark::Running);
            cx.notify();
        })
    });
    settle(cx);
    cx.update(|_, cx| {
        let last = from_windows(cx).unwrap();
        assert_eq!(last.chats.len(), 2);
        // Without the account's shared preferences only this computer is sure.
        let alone = without_windows(&last, cx);
        assert_eq!(alone.devices.len(), 1);
        assert!(alone.chats.is_empty());
        let shared = windows::shared_preferences(false, cx);
        shared.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
        let after = without_windows(&last, cx);
        let cards: Vec<_> = after.chats.iter().map(|c| c.card.clone()).collect();
        assert_eq!(cards, [unread.as_str()]);
        let names = |o: &crate::app::background::overview::Overview| {
            o.devices.iter().map(|d| (d.key.clone(), d.name.clone())).collect::<Vec<_>>()
        };
        assert_eq!(names(&after), names(&last));
    });
}
