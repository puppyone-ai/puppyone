//! Actual shell layouts and the ordinary quit barrier. The capture service
//! only advertises a version; there is no feed, archive or installer.
use super::*;
use crate::features::{chat_session::UnifiedChatItem, updates};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt;
use std::rc::Rc;

fn advertise_update(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        updates::init(windows::quit_all, cx);
        assert_eq!(
            updates::state(cx).unwrap().status,
            updates::Status::Disabled
        );
        updates::install_fixture("downloaded", cx);
    });
}

fn ready(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    advertise_update(cx);
    let (shell, cx) = setup(cx);
    command(&shell, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
    cx.run_until_parked();
    draw(cx);
    (shell, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let target = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(target.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

fn one_notice(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let trigger = cx.debug_bounds("ade-update").expect("update notice");
    // A pane owns its header height (52px in Default). Only the separate
    // window title bar uses the fixed 40px metric.
    if let Some(chrome) = cx.debug_bounds("ade-trailing-chrome") {
        assert_eq!(chrome.top(), px(0.));
        assert!(chrome.left() <= trigger.left() && trigger.right() <= chrome.right());
        assert!(chrome.top() <= trigger.top() && trigger.bottom() <= chrome.bottom());
    } else {
        assert!(trigger.top() >= px(0.) && trigger.bottom() <= px(theme::HEADER));
    }
    cx.update(|w, _| {
        assert_eq!(w.find_all("titlebar-update").len(), 1);
        assert!(w.find("titlebar-update").label().unwrap().contains("0.4.5"));
        assert!(trigger.right() < w.viewport_size().width);
    });
    if let Some(computer) = cx.debug_bounds("toggle-right-sidebar") {
        assert!(trigger.right() <= computer.left());
    }
    trigger
}

fn chat(shell: &Entity<Shell>, scenario: &str, cx: &mut VisualTestContext) -> usize {
    let bench = shell.read_with(cx, |s, _| s.agent.bench.clone());
    let group = bench.update_in(cx, |b, w, cx| {
        let (group, tab) = b.active_blank_launcher().unwrap();
        let item = Rc::new(UnifiedChatItem::lab_fixture(scenario, w, cx));
        b.place(group, Some(tab), item, cx).unwrap();
        group as usize
    });
    cx.run_until_parked();
    draw(cx);
    group
}

#[gpui::test]
fn both_headers_keep_the_notice_when_drawers_toggle_and_retire_details_on_ide_switch(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = ready(cx);
    for hidden in [true, false] {
        shell.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(|p| p.experimental.hidden_header = hidden, cx)
            })
        });
        cx.run_until_parked();
        draw(cx);
        one_notice(cx);
        command(&shell, cx, Command::ToggleExplorer);
        one_notice(cx);
        click(cx, "toggle-right-sidebar");
        assert!(cx.debug_bounds("toggle-right-sidebar").is_none());
        one_notice(cx);
        click(cx, "ade-update");
        assert!(cx.debug_bounds("ade-update-restart").is_some());
        let point = point(px(80.), px(180.));
        cx.simulate_click(point, Modifiers::none());
        draw(cx);
        assert!(cx.debug_bounds("ade-update-details").is_none());
        command(&shell, cx, Command::ToggleRightSidebar);
        command(&shell, cx, Command::ToggleExplorer);
        one_notice(cx);
    }
    click(cx, "ade-update");
    press(cx, "secondary-shift-a");
    assert!(cx.debug_bounds("ade-update").is_none());
    assert!(cx.debug_bounds("ade-update-details").is_none());
    assert_eq!(
        shell.read_with(cx, |s, cx| s.workspace_view(cx)),
        WorkspaceView::Files
    );
    press(cx, "secondary-shift-a");
    assert_eq!(
        shell.read_with(cx, |s, cx| s.workspace_view(cx)),
        WorkspaceView::Agent
    );
    one_notice(cx);
    assert!(cx.debug_bounds("ade-update-details").is_none());
}

#[gpui::test]
fn split_chat_keeps_one_notice_and_a_narrow_pane_keeps_the_computer_clickable(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = ready(cx);
    cx.simulate_resize(size(px(1440.), px(850.)));
    let group = chat(&shell, "chat-running", cx);
    let wide = one_notice(cx);
    let split = Box::leak(format!("workbench-pane-split-right-{group}").into_boxed_str());
    click(cx, split);
    assert_eq!(
        shell.read_with(cx, |s, cx| s.agent.bench.read(cx).global_tabs(cx).len()),
        2
    );
    assert!(one_notice(cx).left() > px(720.));
    cx.simulate_resize(size(px(970.), px(760.)));
    draw(cx);
    let narrow = one_notice(cx);
    assert!(
        narrow.size.width < wide.size.width,
        "{wide:?} -> {narrow:?}"
    );
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-details").is_some());
    click(cx, "ade-update-later");
    click(cx, "toggle-right-sidebar");
    assert!(cx.debug_bounds("inspector-drawer-header").is_some());
    one_notice(cx);
}

#[gpui::test]
fn later_and_escape_return_to_the_same_editable_draft(cx: &mut TestAppContext) {
    let (shell, cx) = ready(cx);
    let input = shell.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        s.agent.launcher.read(cx).tab_input(tab).unwrap()
    });
    cx.update(|w, cx| input.read(cx).focus_handle(cx).focus(w, cx));
    draw(cx);
    cx.simulate_input("draft");
    assert_eq!(input.read_with(cx, |i, _| i.text().to_owned()), "draft");
    for later in [true, false] {
        click(cx, "ade-update");
        assert!(cx.debug_bounds("ade-update-details").is_some());
        if later {
            click(cx, "ade-update-later");
        } else {
            press(cx, "escape");
        }
        assert!(cx.debug_bounds("ade-update-details").is_none());
        cx.update(|w, cx| assert!(input.read(cx).focus_handle(cx).is_focused(w)));
        cx.simulate_input("!");
    }
    assert_eq!(input.read_with(cx, |i, _| i.text().to_owned()), "draft!!");
    assert!(!cx.read(windows::quitting));
}

#[gpui::test]
fn a_failed_document_save_blocks_restart_and_keeps_the_update_and_draft(cx: &mut TestAppContext) {
    advertise_update(cx);
    let (shell, storage, cx) = save_status::hosted(cx);
    storage
        .failing_writes
        .store(1, std::sync::atomic::Ordering::SeqCst);
    save_status::type_text(&shell, cx, " pending");
    command(&shell, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
    cx.run_until_parked();
    draw(cx);
    click(cx, "ade-update");
    click(cx, "ade-update-restart");
    save_status::until(&shell, cx, |cx| {
        cx.debug_bounds("dialog-command:KeepWindowOpen").is_some()
    });
    click(cx, "dialog-command:KeepWindowOpen");
    assert!(!cx.read(windows::quitting));
    assert_eq!(
        cx.read(updates::state).unwrap().status,
        updates::Status::Downloaded
    );
    assert_eq!(*storage.text.lock().unwrap(), "original");
    assert!(shell.read_with(cx, |s, cx| s.files(cx).dirty && !s.files(cx).allow_quit));
    one_notice(cx);
    command(&shell, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    let editor = shell.read_with(cx, |s, cx| s.editor.read(cx).front.clone());
    assert_eq!(
        editor.read_with(cx, |e, cx| e.text(cx).unwrap()),
        "original pending"
    );
}

#[gpui::test]
fn a_running_task_in_another_window_warns_without_starting_a_quit(cx: &mut TestAppContext) {
    let (first, first_cx) = ready(cx);
    chat(&first, "chat-running", first_cx);
    one_notice(first_cx);
    let (second, second_cx) = setup(cx);
    command(
        &second,
        second_cx,
        Command::SetWorkspaceView(WorkspaceView::Agent),
    );
    second_cx.run_until_parked();
    draw(second_cx);
    assert_eq!(second_cx.read(windows::count), 2);
    assert!(!second.read_with(second_cx, |s, cx| s.agent.bench.read(cx).has_running(cx)));
    one_notice(second_cx);
    click(second_cx, "ade-update");
    assert!(second_cx.debug_bounds("ade-update-running").is_some());
    click(second_cx, "ade-update-later");
    assert!(!second_cx.read(windows::quitting));
    assert!(second_cx.read(windows::has_running_sessions));
}

fn press(cx: &mut VisualTestContext, key: &str) {
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn keyboard_opens_the_details_and_escape_returns_to_the_trigger_without_restarting(
    cx: &mut TestAppContext,
) {
    let (_shell, cx) = ready(cx);
    for _ in 0..80 {
        if cx.update(|w, _| w.find("titlebar-update").focused() == Some(true)) {
            break;
        }
        cx.update(|w, cx| w.focus_next(cx));
        draw(cx);
    }
    for key in ["enter", "space"] {
        cx.update(|w, _| assert_eq!(w.find("titlebar-update").focused(), Some(true)));
        press(cx, key);
        assert!(cx.debug_bounds("ade-update-details").is_some(), "{key}");
        press(cx, "escape");
        assert!(cx.debug_bounds("ade-update-details").is_none());
        assert!(!cx.read(windows::quitting));
    }
}

#[gpui::test]
fn running_chat_gets_a_safe_choice_then_normal_quit_and_escape_restores_the_offer(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = ready(cx);
    chat(&shell, "chat-running", cx);
    assert!(cx.read(windows::has_running_sessions));
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-running").is_some());
    click(cx, "ade-update-later");
    assert!(!cx.read(windows::quitting));
    for cancel in ["escape", "dialog-command:CancelProcessQuit", "dialog-close"] {
        click(cx, "ade-update");
        click(cx, "ade-update-restart");
        assert!(cx.read(windows::quitting));
        assert!(
            cx.debug_bounds("dialog-command:CancelProcessQuit")
                .is_some()
        );
        assert_eq!(
            cx.read(updates::state).unwrap().status,
            updates::Status::Installing
        );
        if cancel == "escape" {
            press(cx, "escape");
        } else {
            click(cx, cancel);
        }
        assert!(!cx.read(windows::quitting), "{cancel}");
        assert!(cx.read(windows::has_running_sessions));
        assert_eq!(
            cx.read(updates::state).unwrap().status,
            updates::Status::Downloaded
        );
        one_notice(cx);
    }
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-restart").is_some());
}
