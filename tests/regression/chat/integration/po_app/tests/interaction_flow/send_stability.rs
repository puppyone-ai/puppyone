//! Measure the actual mounted chat, including the interval before submit returns.
use super::*;

const CARD: &str = "agent-composer-card";
const CONFIRMED: &str = "agent-user-message:sent-1:user";

fn history(cx: &mut TestAppContext) -> (Chat, &mut VisualTestContext) {
    history_with_motion_preference(cx, false)
}

fn history_with_motion_preference(
    cx: &mut TestAppContext,
    reduce_motion: bool,
) -> (Chat, &mut VisualTestContext) {
    history_on(cx, reduce_motion, super::combined::models())
}

fn history_on(
    cx: &mut TestAppContext,
    reduce_motion: bool,
    caps: MachineCapabilities,
) -> (Chat, &mut VisualTestContext) {
    cx.update(|cx| cx.set_reduce_motion(reduce_motion));
    let mut previous = running();
    previous.provider_id = Some("codex".into());
    previous.prompt = "继续".into();
    previous.state = DurableRunState::Succeeded;
    previous.assistant_text = "A paragraph of history.\n\n".repeat(22);
    let (chat, cx) = setup_on(cx, caps, Some(previous));
    cx.simulate_resize(size(px(538.), px(625.)));
    cx.simulate_input("继续");
    draw(cx);
    (chat, cx)
}

fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    // Deliver exactly one frame on the test clock. Platform requests can
    // be throttled by the inactive window's wall clock.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    draw(cx);
}

fn submit(cx: &mut TestAppContext, caps: MachineCapabilities, push_first: bool) {
    let (chat, cx) = history_on(cx, false, caps);
    let card = cx.debug_bounds(CARD).unwrap();
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    advance(cx, 240);
    let state = chat.ctrl.snapshot();
    assert!(state.submitting);
    let id = state.pending_request_id.unwrap();
    let preview = Box::leak(format!("agent-user-message:pending:{id}").into_boxed_str());
    let row = Box::leak(format!("agent-row:row:submission:{id}").into_boxed_str());
    let first = cx.debug_bounds(preview).unwrap();
    let first_row = cx.debug_bounds(row).unwrap();
    assert_eq!(cx.debug_bounds(CARD), Some(card));
    if push_first {
        chat.machine.push(|r| {
            *r = running();
            r.id = "sent-1".into();
            r.request_id = id;
            r.provider_id = Some("codex".into());
            r.prompt = "继续".into();
        });
        draw(cx);
        let state = chat.ctrl.snapshot();
        assert!(state.submitting, "the receipt is still outstanding");
        assert!(state.pending_prompt.is_none());
        assert!(state.pending_transcript().is_none());
        assert!(
            cx.debug_bounds(preview).is_none(),
            "duplicate pending bubble"
        );
        assert_eq!(cx.debug_bounds(CONFIRMED), Some(first));
        assert_eq!(cx.debug_bounds(row), Some(first_row));
    }
    chat.release_and_follow(cx, release);
    chat.until(cx, |cx| {
        !chat.ctrl.snapshot().submitting && cx.debug_bounds(CONFIRMED).is_some()
    });
    assert!(cx.debug_bounds(preview).is_none());
    assert_eq!(cx.debug_bounds(CONFIRMED), Some(first));
    assert_eq!(cx.debug_bounds(row), Some(first_row));
    assert_eq!(cx.debug_bounds(CARD), Some(card));
    let turns = shown_turns(&chat.ctrl);
    assert_eq!(
        turns.len(),
        2,
        "identical text in distinct turns must survive"
    );
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
}

#[gpui::test]
fn early_push_replaces_only_its_own_preview(cx: &mut TestAppContext) {
    submit(cx, super::combined::models(), true);
}

#[gpui::test]
fn server_early_push_does_not_render_a_second_bubble(cx: &mut TestAppContext) {
    let mut caps = super::combined::models();
    caps.reports_session_state = true;
    submit(cx, caps, true);
}

#[gpui::test]
fn normal_receipt_keeps_the_submitted_bubble_in_place(cx: &mut TestAppContext) {
    submit(cx, super::combined::models(), false);
}

#[gpui::test]
fn visible_answer_grows_without_rebounding_on_completion(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    let card = cx.debug_bounds(CARD).unwrap();
    cx.simulate_keystrokes("enter");
    draw(cx);
    advance(cx, 240);
    let mut y = cx.debug_bounds(CONFIRMED).unwrap().top();
    chat.machine.push(|r| r.append_reply("A short answer.\n\n"));
    for _ in 0..32 {
        cx.executor().advance_clock(Duration::from_millis(20));
        draw(cx);
        let next = cx.debug_bounds(CONFIRMED).unwrap().top();
        assert!(
            next <= y,
            "answer shrank while appearing: {y:?} -> {next:?}"
        );
        y = next;
    }
    assert!(cx.debug_bounds("agent-reply-dots").is_some());
    chat.machine.push(|r| r.state = DurableRunState::Succeeded);
    draw(cx);
    assert_eq!(cx.debug_bounds(CONFIRMED).unwrap().top(), y);
    assert_eq!(cx.debug_bounds(CARD), Some(card));
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
}

#[gpui::test]
fn tool_activity_and_reply_do_not_reclaim_a_scrolled_view(cx: &mut TestAppContext) {
    use gpui::{ScrollDelta, ScrollWheelEvent, point};
    let (chat, cx) = history(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    advance(cx, 64);
    let sent = cx.debug_bounds(CONFIRMED).unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: point(px(260.), px(260.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(40.))),
        ..Default::default()
    });
    draw(cx);
    let anchor = cx.debug_bounds(CONFIRMED).unwrap();
    assert!(anchor.top() > sent.top());
    chat.machine.push(|r| {
        r.tools.push(DurableToolCall {
            call_id: "check".into(),
            name: "bash".into(),
            state: "executing".into(),
            text_offset: Some(0),
            ..Default::default()
        })
    });
    draw(cx);
    assert_eq!(cx.debug_bounds(CONFIRMED), Some(anchor));
    chat.machine.push(|r| {
        r.tools[0].state = "completed".into();
        r.append_reply("Done.\n\n");
    });
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(20));
        draw(cx);
        assert_eq!(cx.debug_bounds(CONFIRMED), Some(anchor));
    }
    chat.machine.push(|r| r.state = DurableRunState::Succeeded);
    draw(cx);
    assert_eq!(cx.debug_bounds(CONFIRMED), Some(anchor));
    assert!(cx.debug_bounds("agent-jump-latest").is_some());
}

fn old_display_notice() -> DurableToolCall {
    let message = "An Agent content item could not be displayed.";
    DurableToolCall {
        call_id: "provider-notice:turn-1:old".into(),
        name: message.into(),
        input: json!({"message":message,"recoverable":true}),
        text_offset: Some(0),
        state: "failed".into(),
        is_error: true,
        ..Default::default()
    }
}

#[gpui::test]
fn a_legacy_notice_and_a_fast_multiline_reply_never_reverse_the_send(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    let top = |cx: &mut VisualTestContext| cx.debug_bounds(CONFIRMED).unwrap().top();
    cx.simulate_keystrokes("enter");
    draw(cx);
    let mut frames = vec![top(cx)];
    chat.machine.push(|r| r.tools.push(old_display_notice()));
    draw(cx);
    assert_eq!(top(cx), frames[0]);
    assert!(
        cx.debug_bounds("agent-step:sent-1:tool:provider-notice:turn-1:old")
            .is_none()
    );
    chat.machine
        .push(|r| r.append_reply("我的意思是，**第一次改完是什么，第二次就接着改什么**。\n\n"));
    for i in 0..36 {
        if i == 6 {
            chat.machine.push(|r| {
                r.append_reply("先收到 3 元，手里就有 13 元。后来又收到 5 元，这 5 元自然加在现在的 13 元上。\n\n字母也一样。现在手里是 D，第二次改的就是 D。");
                r.state = DurableRunState::Succeeded;
            });
            draw(cx);
            assert_eq!(top(cx), *frames.last().unwrap());
        }
        advance(cx, 16);
        frames.push(top(cx));
    }
    assert!(frames.windows(2).all(|p| p[1] <= p[0]), "{frames:?}");
    assert_eq!(frames[32], frames[36]);
}

#[gpui::test]
fn stopped_before_any_output(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let check = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.debug_bounds(CONFIRMED).unwrap().top()
    };
    advance(cx, 240);
    let running = check(cx);
    chat.machine.push(|r| r.stop_requested = true);
    let stop = check(cx);
    chat.machine.push(|r| r.state = DurableRunState::Stopped);
    let done = check(cx);
    assert_eq!(running, stop);
    assert_eq!(stop, done);
}

#[gpui::test]
fn reduced_motion_moves_history_immediately_and_never_restarts_on_receipt(cx: &mut TestAppContext) {
    let (chat, cx) = history_with_motion_preference(cx, true);
    let y = |cx: &mut VisualTestContext| {
        cx.debug_bounds("agent-assistant-body:run-1:assistant")
            .unwrap()
            .top()
    };
    let start = y(cx);
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let settled = y(cx);
    assert!(settled < start, "expected a single immediate move");
    advance(cx, 64);
    assert_eq!(y(cx), settled);
    chat.release_and_follow(cx, release);
    assert_eq!(y(cx), settled);
    advance(cx, 240);
    assert_eq!(y(cx), settled);
}

#[gpui::test]
fn sending_moves_history_gradually_and_the_receipt_does_not_restart_it(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    let previous = "agent-assistant-body:run-1:assistant";
    let y = |cx: &mut VisualTestContext| cx.debug_bounds(previous).unwrap().top();
    let start = y(cx);
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let mut frames = vec![y(cx)];
    for i in 0..16 {
        advance(cx, 16);
        frames.push(y(cx));
        if i == 3 {
            chat.release_and_follow(cx, release.clone());
            assert_eq!(y(cx), *frames.last().unwrap());
        }
    }
    assert_eq!(frames[0], start, "{frames:?}");
    assert!(
        frames[..8].windows(2).all(|p| p[0] > p[1]) && frames[7] > frames[14],
        "{frames:?}"
    );
    assert!(frames.windows(2).all(|p| p[0] >= p[1]), "{frames:?}");
    assert_eq!(frames[14], frames[16]);
}

#[gpui::test]
fn computer_picker_in_reply_keeps_the_editor_in_place_and_offers_local_files(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = history(cx);
    let attach = cx.debug_bounds("agent-template-attach").unwrap();
    cx.simulate_input(" @");
    draw(cx);
    assert!(cx.debug_bounds("computer-empty").is_some());
    assert!(cx.debug_bounds("computer-attach-files").is_none());
    assert_eq!(cx.debug_bounds("agent-template-attach"), Some(attach));
    click(cx, "agent-template-attach");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|p| {
        assert!(p.files && p.multiple && !p.directories);
        None
    });
    assert!(cx.debug_bounds("computer-picker").is_none());
    assert!(cx.debug_bounds("computer-empty").is_none());
    assert_eq!(chat.text(cx), "继续 @");
}

#[gpui::test]
fn computer_directory_in_private_chat_is_automatic_until_local_only(cx: &mut TestAppContext) {
    use crate::features::{cloud::account, computers, flags};
    let mut caps = super::combined::models();
    caps.supported_ops
        .extend(["chat_computers".into(), "chat_directory".into()]);
    let (chat, cx) = setup_on(cx, caps, None);
    cx.update(|_,cx| {
        account::install_signed_in_fixture(cx);
        flags::open_personal_computers_rollout(cx);
        let data = json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"Desk","state":"active","online":true,
            "folders":[{"name":"Project","id":"11111111-1111-4111-8111-111111111111","revision":2,
            "state":"active","capabilities":["folder.read","folder.write","folder.shell"]}]}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx,|h,cx| {
            h.install_fixture(&data,"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",cx);
            h.install(pool,h.devices().to_vec(),cx);
        });
    });

    cx.simulate_input("find my phone");
    draw(cx);
    assert!(cx.debug_bounds("chat-computer-scope").is_some());
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| !chat.machine.turns.lock().unwrap().is_empty());
    {
        let turns = chat.machine.turns.lock().unwrap();
        let route = turns[0].computer().unwrap();
        assert!(route.directory && route.intent.is_none());
        assert_eq!(turns[0].prompt_text(), "find my phone");
    }
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    chat.until(cx, |_| {
        let state = chat.ctrl.snapshot();
        !state.running() && !state.computer_pending
    });
    draw(cx);
    assert!(chat.ctrl.snapshot().chat_computers.is_empty());
    click(cx, "chat-computer-scope");
    cx.simulate_input("local");
    draw(cx);
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| chat.machine.turns.lock().unwrap().len() == 2);
    assert!(chat.machine.turns.lock().unwrap()[1].computer().is_none());
}

#[gpui::test]
fn computer_picker_in_first_turn_passes_a_reference_only_after_selection(cx: &mut TestAppContext) {
    use crate::features::chat_session::computers::LauncherSubmission;
    use crate::features::{cloud::account, computers, flags};
    let mut caps = super::combined::models();
    caps.supported_ops
        .extend(["chat_computers".into(), "chat_directory".into()]);
    let (chat, cx) = setup_on(cx, caps, None);
    cx.update(|_,cx| {
        account::install_signed_in_fixture(cx);
        flags::open_personal_computers_rollout(cx);
        let data = json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"Desk","state":"active","online":true,
            "folders":[{"name":"Project","id":"11111111-1111-4111-8111-111111111111","revision":2,
            "state":"active","capabilities":["folder.read","folder.write","folder.shell"]}]}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx,|h,cx| {
            h.install_fixture(&data,"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",cx);
            h.install(pool,h.devices().to_vec(),cx);
        });
    });
    cx.simulate_input("compare @Desk");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert!(cx.debug_bounds("chat-computer").is_some());
    click(cx, "chat-computer");
    assert!(cx.debug_bounds("select-computer-0").is_some());
    click(cx, "select-computer-0");
    click(cx, "remove-chat-computer");
    assert!(cx.debug_bounds("chat-computer").is_none());
    // Removing the grant does not rewrite the text.
    assert_eq!(chat.text(cx).trim(), "compare @Desk");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("compare @Desk");
    draw(cx);
    click(cx, "computer-peer-0");
    assert!(cx.debug_bounds("chat-computer").is_some());
    assert!(cx.debug_bounds("computer-picker").is_none());
    let mut submission = LauncherSubmission::plain(&chat.text(cx));
    submission.computer = chat.panel.read_with(cx, |panel, _| panel.computer.clone());
    chat.panel.update_in(cx, |panel, window, cx| {
        panel.set_launcher_submission(submission, window, cx)
    });
    chat.until(cx, |_| !chat.machine.turns.lock().unwrap().is_empty());
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].computer().unwrap().alias, "Desk");
    assert_eq!(turns[0].prompt_text(), "compare @Desk");
    let first = turns[0].computer().unwrap().clone();
    assert!(first.intent.as_ref().unwrap().explicit);
    drop(turns);
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    chat.until(cx, |_| {
        let s = chat.ctrl.snapshot();
        !s.running() && !s.chat_computers.is_empty()
    });
    draw(cx);
    assert!(cx.debug_bounds("chat-computer").is_some());
    // Exercise the exact selection boundary again with stale and narrower snapshots.
    chat.panel.update_in(cx, |panel, window, cx| {
        let original = chat.ctrl.snapshot();
        for change in 0..3 {
            let mut stale = original.clone();
            let saved = &mut stale.chat_computers[0];
            match change {
                0 => saved.account = "0".repeat(64),
                1 => saved.registration = "replaced".into(),
                _ => saved.commands[0].1 += 1,
            }
            assert!(panel.computer.selection(&stale, window, cx).is_err());
        }
        let mut narrower = original;
        narrower.chat_computers[0].commands.clear();
        assert!(panel.computer.selection(&narrower, window, cx).is_err());
    });
    cx.simulate_input("continue");
    draw(cx);
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| chat.machine.turns.lock().unwrap().len() == 2);
    let turns = chat.machine.turns.lock().unwrap();
    let next = turns[1].computer().unwrap();
    assert_eq!(turns[1].prompt_text(), "continue");
    assert_ne!(first.endpoint, next.endpoint);
    assert!(!next.intent.as_ref().unwrap().explicit);
    assert_eq!(
        first.intent.unwrap().selection,
        next.intent.as_ref().unwrap().selection
    );
    drop(turns);
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    chat.until(cx, |_| {
        let s = chat.ctrl.snapshot();
        !s.running() && !s.chat_computers.is_empty()
    });
    draw(cx);
    click(cx, "remove-chat-computer");
    chat.until(cx, |_| {
        let s = chat.ctrl.snapshot();
        s.chat_computers.is_empty() && !s.computer_pending
    });
    cx.simulate_input("local");
    draw(cx);
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| chat.machine.turns.lock().unwrap().len() == 3);
    assert!(chat.machine.turns.lock().unwrap()[2].computer().is_none());
}

#[gpui::test]
fn computer_picker_in_reply_navigates_online_peers_and_keeps_typing(cx: &mut TestAppContext) {
    use crate::features::{cloud::account, computers, flags};
    let (chat, cx) = history(cx);
    cx.update(|_, cx| {
        account::install_signed_in_fixture(cx);
        flags::open_personal_computers_rollout(cx);
        let data = json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"CNM","state":"active","online":true,
                "client_disabled":["apps"],"folders":[{"name":"Home","id":"11111111-1111-4111-8111-111111111111","revision":2,
                "state":"active","is_home":true,"capabilities":["folder.read"]}]},
            {"id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","name":"Offline","state":"active",
                "online":false,"folders":[]},
            {"id":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","name":"Studio Mac","state":"active","online":true,
                "folders":[{"name":"One","id":"22222222-2222-4222-8222-222222222222","revision":2,
                "state":"active","capabilities":["folder.read","folder.write","folder.shell"]},
                {"name":"Two","id":"33333333-3333-4333-8333-333333333333","revision":2,
                "state":"active","capabilities":["folder.read","folder.write","folder.shell"]}]}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx, |h, cx| {
            h.install_fixture(&data, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", cx);
            h.install(pool, h.devices().to_vec(), cx);
        });
    });
    let access = |cx: &mut VisualTestContext| {
        chat.panel.update_in(cx, |panel, window, cx| {
            panel
                .computer
                .selection(&chat.ctrl.snapshot(), window, cx)
                .unwrap()
                .remove(0)
                .access
        })
    };
    let card = cx.debug_bounds(CARD).unwrap();
    cx.simulate_input(" @");
    draw(cx);
    assert_eq!(cx.debug_bounds(CARD), Some(card));
    cx.simulate_keystrokes("down up enter");
    draw(cx);
    assert!(cx.debug_bounds("computer-picker").is_none());
    assert!(cx.debug_bounds("chat-computer").is_some());
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    cx.simulate_input("检查状态");
    draw(cx);
    assert_eq!(chat.text(cx).trim(), "继续 @Studio-Mac检查状态");
    // Two human project shells cannot become Chat scopes or trigger a prompt.
    let selected = access(cx).folder_revision();
    assert!(selected.0.starts_with("apps:"));
    assert!(!cx.has_pending_prompt());

    click(cx, "chat-computer");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(chat.text(cx).trim(), "继续 @Studio-Mac检查状态");
    assert_eq!(access(cx).folder_revision(), selected);
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| !chat.machine.turns.lock().unwrap().is_empty());
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].computer().unwrap().alias, "Studio-Mac");
}

#[gpui::test]
fn computer_picker_in_reply_never_submits_an_empty_result(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    cx.simulate_input(" @missing");
    draw(cx);
    assert!(cx.debug_bounds("computer-empty").is_some());
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert_eq!(chat.text(cx), "继续 @missing");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("computer-picker").is_none());
    assert_eq!(chat.text(cx), "继续 @missing");
}

#[gpui::test]
fn computer_picker_updates_only_the_selected_lease_while_running(cx: &mut TestAppContext) {
    use crate::features::{cloud::account, computers, flags};
    let mut caps = super::combined::models();
    use crate::agent::contract::session_port::permission;
    caps.providers[0].modes = vec![permission::DEFAULT.into(), permission::UNTRUSTED.into()];
    caps.supported_ops.push("chat_computers".into());
    let (chat, cx) = history_on(cx, false, caps);
    cx.update(|_, cx| {
        account::install_signed_in_fixture(cx);
        flags::open_personal_computers_rollout(cx);
        let data = json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"CNM","platform":"windows",
            "state":"active","online":true,"exec_grant":"11111111-1111-4111-8111-111111111111"},
            {"id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","name":"Ding","platform":"darwin",
            "state":"active","online":true,"exec_grant":"22222222-2222-4222-8222-222222222222"}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx, |h, cx| {
            h.install_fixture(&data, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", cx);
            h.install(pool, h.devices().to_vec(), cx);
        });
    });
    chat.until(cx, |_| !chat.ctrl.snapshot().computer_pending);
    let original_card = cx.debug_bounds(CARD);
    assert!(cx.debug_bounds("chat-computers").is_none());
    for (i, name) in ["CNM", "Ding"].iter().enumerate() {
        cx.simulate_input(&format!(" @{name}"));
        draw(cx);
        cx.simulate_keystrokes("enter");
        chat.until(cx, |_| {
            let state = chat.ctrl.snapshot();
            !state.computer_pending && state.chat_computers.len() == i + 1
        });
    }
    draw(cx);
    let card = cx.debug_bounds(CARD).unwrap();
    let chip = cx.debug_bounds("chat-computer-1").unwrap();
    assert_eq!(Some(card), original_card);
    assert!(chip.top() >= card.bottom());
    let first = cx.debug_bounds("chat-computer").unwrap();
    let model = cx.debug_bounds("agent-unified-picker:Alpha").unwrap();
    assert!(chip.left() >= first.right() && chip.right() <= model.left());
    assert!((chip.center().y - model.center().y).abs() <= px(1.));
    let permission = cx.debug_bounds("agent-permission").unwrap();
    assert!(permission.right() <= first.left());
    cx.simulate_resize(size(px(340.), px(625.)));
    draw(cx);
    let strip = cx.debug_bounds("chat-computers").unwrap();
    let narrow_permission = cx.debug_bounds("agent-permission").unwrap();
    let narrow_model = cx.debug_bounds("agent-unified-picker:Alpha").unwrap();
    assert!(strip.size.width > px(0.));
    assert!(narrow_permission.right() <= strip.left() && strip.right() <= narrow_model.left());
    assert!(narrow_model.right() <= px(340.));
    cx.simulate_resize(size(px(538.), px(625.)));
    draw(cx);
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| {
        chat.ctrl.snapshot().active_computers.len() == 2 && !chat.ctrl.snapshot().submitting
    });
    let refs = chat.machine.turns.lock().unwrap()[0]
        .computers()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].alias, "CNM");
    assert_eq!(refs[1].alias, "Ding");
    for reference in &refs {
        let selection = &reference.intent.as_ref().unwrap().selection;
        assert_eq!(
            selection.commands,
            vec![(format!("apps:{}", selection.registration), 1)]
        );
    }
    assert!(
        refs.iter()
            .all(|r| std::path::Path::new(&r.endpoint).exists())
    );
    click(cx, "remove-chat-computer");
    chat.until(cx, |_| {
        let state = chat.ctrl.snapshot();
        !state.computer_pending && state.active_computers.len() == 1
    });
    assert!(!std::path::Path::new(&refs[0].endpoint).exists());
    assert!(std::path::Path::new(&refs[1].endpoint).exists());
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    chat.until(cx, |_| !chat.ctrl.snapshot().running());
    cx.simulate_input("继续");
    draw(cx);
    cx.simulate_keystrokes("enter");
    chat.until(cx, |_| chat.machine.turns.lock().unwrap().len() == 2);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns[1].computers().count(), 1);
    assert_eq!(turns[1].computer().unwrap().alias, "Ding");
    assert_ne!(turns[1].computer().unwrap().endpoint, refs[1].endpoint);
}
