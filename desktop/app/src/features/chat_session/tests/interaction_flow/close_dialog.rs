//! A real conversation inside the workbench; the port, not the harness,
//! determines whether closing a chat asks, blocks, or simply releases it.
use super::*;
use crate::agent::contract::session_port::SessionClosePolicy;
use crate::features::agent_bench::AgentBench;
use gpui::{AppContext as _, Modifiers, point};
use std::rc::Rc;

const CANCEL: &str = "workbench-close-dialog-cancel";
const CONFIRM: &str = "workbench-close-dialog-confirm";
const DISMISS: &str = "workbench-close-dialog-dismiss";

struct Mounted {
    root: tempfile::TempDir,
    bench: Entity<AgentBench>,
    notifications: async_channel::Receiver<()>,
    chat: Chat,
    close: &'static str,
}

fn bench(
    cx: &mut TestAppContext,
    initial: Option<DurableRun>,
) -> (Mounted, &mut VisualTestContext) {
    init(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let root = tempfile::tempdir().unwrap();
    let mut caps = MachineCapabilities::local(vec![], false, true);
    caps.close_policy = if initial.is_some() {
        SessionClosePolicy::ConfirmWhileRunning
    } else {
        SessionClosePolicy::BlockWhileUnconfirmed
    };
    let sid = initial.as_ref().map(|r| r.session_id.clone());
    let machine = Machine::new(caps, initial);
    let (wake, rx) = Wake::channel();
    let notifications = rx.clone();
    let ctrl = UnifiedSessionController::new(machine.clone(), sid, None, wake);
    // Unlike an ADE pane (which leaves a chat running in its card), a
    // project tab actually closes. Its layout is restored by a disk worker.
    cx.executor().allow_parking();
    let (bench, cx) = cx.add_window_view(AgentBench::new);
    show_project(&bench, root.path(), cx);
    let (tab, panel) = bench.update_in(cx, |bench, window, cx| {
        let (group, tab) = bench.prepare_launch_slot(cx).unwrap();
        let panel = cx.new(|cx| UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx));
        let item = UnifiedChatItem::new(panel.clone(), root.path().to_owned());
        (bench.place(group, tab, Rc::new(item), cx).unwrap(), panel)
    });
    cx.simulate_resize(size(px(880.), px(720.)));
    draw(cx);
    click(cx, "agent-composer-input");
    cx.simulate_input("draft");
    draw(cx);
    let close = Box::leak(format!("workbench-close-{tab}").into_boxed_str());
    let chat = Chat {
        machine,
        ctrl,
        panel,
    };
    assert_eq!(chat.text(cx), "draft");
    (
        Mounted {
            root,
            bench,
            notifications,
            chat,
            close,
        },
        cx,
    )
}

fn show_project(bench: &Entity<AgentBench>, root: &std::path::Path, cx: &mut VisualTestContext) {
    bench.update(cx, |bench, cx| bench.show_isolated(root.to_owned(), cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while bench.read_with(cx, |bench, _| bench.loading()) {
        assert!(Instant::now() < deadline, "layout restore timed out");
        cx.run_until_parked();
        std::thread::yield_now();
    }
    draw(cx);
}

fn ask(cx: &mut TestAppContext) -> (Mounted, &mut VisualTestContext) {
    let (app, cx) = bench(cx, Some(permissions(1)));
    assert!(cx.debug_bounds(ALLOW).is_some());
    click(cx, app.close);
    assert!(cx.debug_bounds(CONFIRM).is_some() && cx.debug_bounds(CANCEL).is_some());
    (app, cx)
}

#[track_caller]
fn kept(app: &Mounted, cx: &mut VisualTestContext) {
    draw(cx);
    assert!(cx.debug_bounds(CONFIRM).is_none() && cx.debug_bounds(CANCEL).is_none());
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 1);
    assert_eq!(app.chat.text(cx), "draft");
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
    assert!(app.chat.machine.turns.lock().unwrap().is_empty());
}

#[gpui::test]
fn escape_returns_typing_to_the_editor_not_the_permission_dock(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    cx.simulate_keystrokes("escape");
    kept(&app, cx);
    cx.simulate_input("!");
    assert_eq!(app.chat.text(cx), "draft!");
    assert!(cx.debug_bounds(ALLOW).is_some());
}

#[gpui::test]
fn cancel_is_the_default_keyboard_choice_for_a_running_chat(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    cx.simulate_keystrokes("enter");
    kept(&app, cx);
}

#[gpui::test]
fn backdrop_dismissal_never_reaches_the_permission_behind_it(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    let p = cx.debug_bounds(ALLOW).unwrap().center();
    cx.simulate_click(p, Modifiers::none());
    kept(&app, cx);
    assert!(cx.debug_bounds(ALLOW).is_some());
}

#[gpui::test]
fn the_backdrop_returns_typing_to_the_draft_without_approving(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    cx.simulate_click(point(px(12.), px(100.)), Modifiers::none());
    kept(&app, cx);
    cx.simulate_input("!");
    assert_eq!(app.chat.text(cx), "draft!");
    assert!(cx.debug_bounds(ALLOW).is_some());
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn leaving_for_an_isolated_project_retires_a_selected_close_choice(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    cx.simulate_keystrokes("right");
    let other = tempfile::tempdir().unwrap();
    show_project(&app.bench, other.path(), cx);
    assert!(cx.debug_bounds(CONFIRM).is_none());
    assert!(cx.debug_bounds(ALLOW).is_none());
    show_project(&app.bench, app.root.path(), cx);
    kept(&app, cx);
    click(cx, app.close);
    cx.simulate_keystrokes("enter");
    kept(&app, cx);
    assert!(cx.debug_bounds(ALLOW).is_some());
}

#[gpui::test]
fn cancel_and_cross_both_leave_the_running_chat_editable(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    click(cx, CANCEL);
    kept(&app, cx);
    click(cx, app.close);
    click(cx, DISMISS);
    kept(&app, cx);
    cx.simulate_input("!");
    assert_eq!(app.chat.text(cx), "draft!");
}

#[gpui::test]
fn a_confirmed_close_neither_stops_nor_approves_the_run(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    click(cx, CONFIRM);
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 0);
    for selector in [CONFIRM, ALLOW, ACTION] {
        assert!(cx.debug_bounds(selector).is_none());
    }
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
    assert!(app.chat.ctrl.snapshot().running());
}

#[gpui::test]
fn closing_a_tab_detaches_its_listener_before_the_next_machine_update(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    assert_eq!(app.notifications.receiver_count(), 2, "probe and chat");
    let weak = app.chat.panel.downgrade();
    drop(app.chat.panel);
    click(cx, CONFIRM);
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 0);
    assert!(weak.upgrade().is_none(), "the bench retained a closed chat");
    assert_eq!(
        app.notifications.receiver_count(),
        1,
        "the chat still listens even though only the session should survive"
    );
    app.chat
        .machine
        .push(|r| r.state = DurableRunState::Stopped);
    draw(cx);
    assert!(!app.chat.ctrl.snapshot().running());
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_terminal_update_retires_the_close_prompt_but_not_the_chat(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    app.chat
        .machine
        .push(|r| r.state = DurableRunState::Succeeded);
    kept(&app, cx);
    assert!(cx.debug_bounds(ALLOW).is_none());
    cx.simulate_input("!");
    assert_eq!(app.chat.text(cx), "draft!");
}

#[gpui::test]
fn a_receipt_retires_the_blocking_dialog_without_replaying_close(cx: &mut TestAppContext) {
    let (app, cx) = bench(cx, None);
    let release = app.chat.machine.delay(cx);
    click(cx, ACTION);
    assert!(app.chat.ctrl.snapshot().submitting);
    click(cx, app.close);
    assert!(cx.debug_bounds(CANCEL).is_some());
    assert!(cx.debug_bounds(CONFIRM).is_none());
    app.chat.release_and_follow(cx, release);
    app.chat.until(cx, |_| !app.chat.ctrl.snapshot().submitting);
    assert!(cx.debug_bounds(CANCEL).is_none());
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 1);
    assert_eq!(app.chat.machine.turns.lock().unwrap().len(), 1);
    click(cx, app.close);
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 0);
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn tab_and_enter_cannot_force_close_an_unconfirmed_submission(cx: &mut TestAppContext) {
    let (app, cx) = bench(cx, None);
    let release = app.chat.machine.delay(cx);
    click(cx, ACTION);
    click(cx, app.close);
    assert!(cx.debug_bounds(CONFIRM).is_none() && cx.debug_bounds(CANCEL).is_some());
    cx.simulate_keystrokes("tab enter");
    draw(cx);
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 1);
    assert!(
        cx.debug_bounds(CANCEL).is_none(),
        "only the safe action is available"
    );
    app.chat.release_and_follow(cx, release);
    assert_eq!(app.chat.machine.turns.lock().unwrap().len(), 1);
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_stream_update_cannot_route_dialog_enter_to_the_chat(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    app.chat
        .machine
        .push(|r| r.assistant_text = "still working".into());
    draw(cx);
    assert!(cx.debug_bounds(CONFIRM).is_some());
    cx.simulate_keystrokes("right enter");
    draw(cx);
    assert_eq!(app.bench.read_with(cx, |b, _| b.tab_count()), 0);
    assert!(app.chat.machine.turns.lock().unwrap().is_empty());
    assert!(app.chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn changing_tab_status_does_not_redirect_a_question_answer_into_the_chat(cx: &mut TestAppContext) {
    let (app, cx) = bench(cx, Some(questions(1)));
    click(cx, OTHER);
    cx.simulate_input("first");
    app.chat.machine.push(|r| r.tools = permissions(1).tools);
    draw(cx);
    assert!(cx.debug_bounds(ALLOW).is_some());
    cx.simulate_input(" second");
    assert_eq!(app.chat.text(cx), "draft");
    click(cx, CONTINUE);
    assert!(
        matches!(&app.chat.machine.controls.lock().unwrap()[0].1, SessionControlAction::ResolveQuestion{answers,..} if answers[0].answers==["first second"])
    );
}

#[gpui::test]
fn reopening_a_prompt_does_not_retain_a_previous_yes_selection(cx: &mut TestAppContext) {
    let (app, cx) = ask(cx);
    cx.simulate_keystrokes("right escape");
    kept(&app, cx);
    click(cx, app.close);
    cx.simulate_keystrokes("enter");
    kept(&app, cx);
    click(cx, app.close);
    cx.simulate_click(point(px(10.), px(100.)), Modifiers::none());
    kept(&app, cx);
}
