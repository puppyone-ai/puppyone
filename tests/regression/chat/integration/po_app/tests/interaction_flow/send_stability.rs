//! Measure the actual mounted chat, including the interval before submit returns.
use super::*;

const CARD: &str = "agent-composer-card";
const CONFIRMED: &str = "agent-user-message:sent-1:user";

fn history(cx: &mut TestAppContext) -> (Chat, &mut VisualTestContext) {
    let mut previous = running();
    previous.provider_id = Some("codex".into());
    previous.prompt = "继续".into();
    previous.state = DurableRunState::Succeeded;
    previous.assistant_text = "A paragraph of history.\n\n".repeat(22);
    let (chat, cx) = setup_on(cx, super::combined::models(), Some(previous));
    cx.simulate_resize(size(px(538.), px(625.)));
    cx.simulate_input("继续");
    draw(cx);
    (chat, cx)
}

fn submit(cx: &mut TestAppContext, push_first: bool) {
    let (chat, cx) = history(cx);
    let card = cx.debug_bounds(CARD).unwrap();
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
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
    submit(cx, true);
}

#[gpui::test]
fn normal_receipt_keeps_the_submitted_bubble_in_place(cx: &mut TestAppContext) {
    submit(cx, false);
}

#[gpui::test]
fn visible_answer_grows_without_rebounding_on_completion(cx: &mut TestAppContext) {
    let (chat, cx) = history(cx);
    let card = cx.debug_bounds(CARD).unwrap();
    cx.simulate_keystrokes("enter");
    draw(cx);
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
    let sent = cx.debug_bounds(CONFIRMED).unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: sent.center(),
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
