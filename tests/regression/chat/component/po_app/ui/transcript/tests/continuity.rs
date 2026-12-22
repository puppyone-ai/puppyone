//! State belonging to a message, tool, or live turn must not outlive it.
use super::*;
use std::time::Duration;

fn setup(cx: &mut TestAppContext) -> (Entity<TranscriptView>, &mut VisualTestContext) {
    crate::localization::set_current("en");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.simulate_resize(size(px(720.), px(620.)));
    (view, cx)
}
fn frame(view: &Entity<TranscriptView>, cx: &mut VisualTestContext, projection: AgentProjection) {
    let working = projection.running_turn().is_some();
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection,
                working,
                ..Default::default()
            },
            cx,
        )
    });
    draw(cx);
    draw(cx);
}
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let b = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(b.center(), Modifiers::none());
    draw(cx);
    draw(cx);
}
fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    draw(cx);
}
fn thoughts(id: &str, summary: &str) -> AgentProjection {
    projected(vec![
        json!({"type":"turn.started","turnId":id,"payload":{"prompt":"inspect"}}),
        json!({"type":"reasoning.summary.delta","turnId":id,"itemId":"think","payload":{"delta":summary}}),
    ])
}
const TOGGLE: &str = "agent-run-status-toggle";
const SUMMARY: &str = "agent-reasoning-summary";
const LIVE: &str = "agent-row:live-tail";

#[gpui::test]
fn reasoning_stays_open_for_deltas_but_a_new_turn_starts_collapsed(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    frame(&view, cx, thoughts("one", "first"));
    assert!(cx.debug_bounds(SUMMARY).is_none());
    click(cx, TOGGLE);
    assert!(cx.debug_bounds(SUMMARY).is_some());
    frame(&view, cx, thoughts("one", "first and more"));
    assert!(cx.debug_bounds(SUMMARY).is_some());
    frame(&view, cx, thoughts("two", "second"));
    assert!(cx.debug_bounds(TOGGLE).is_some());
    assert!(
        cx.debug_bounds(SUMMARY).is_none(),
        "new turn inherited the old disclosure"
    );
}

#[gpui::test]
fn reconnecting_replaces_thinking_then_streaming_retires_both(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let mut p = thoughts("t", "inspect");
    frame(&view, cx, p.clone());
    click(cx, TOGGLE);
    p.connection_status=Some(serde_json::from_value(json!({"state":"reconnecting","message":"connecting","attempt":1,"maxAttempts":5,"turnId":"t","sequence":3})).unwrap());
    frame(&view, cx, p);
    assert!(cx.debug_bounds(LIVE).is_some());
    assert!(cx.debug_bounds(TOGGLE).is_none() && cx.debug_bounds(SUMMARY).is_none());
    let p = projected(vec![
        json!({"type":"turn.started","turnId":"t","payload":{"prompt":"inspect"}}),
        json!({"type":"assistant.delta","turnId":"t","itemId":"reply","payload":{"delta":"hello\n\n"}}),
    ]);
    frame(&view, cx, p);
    assert!(cx.debug_bounds(LIVE).is_none());
}

fn tool(status: &str, output: &str) -> AgentProjection {
    let mut events = vec![
        json!({"type":"turn.started","turnId":"t","payload":{"prompt":"inspect"}}),
        json!({"type":"tool.started","turnId":"t","itemId":"tool1","payload":{"kind":"tool","tool":"bash","label":"bash","status":"running","input":{"command":"pwd"}}}),
        json!({"type":"command.output.delta","turnId":"t","itemId":"tool1","payload":{"delta":output}}),
    ];
    if status != "running" {
        events.push(json!({"type":"tool.completed","turnId":"t","itemId":"tool1","payload":{"kind":"tool","tool":"bash","status":status,"input":{"command":"pwd"}}}));
        events.push(json!({"type":"turn.completed","turnId":"t","payload":{}}));
    }
    projected(events)
}
fn exercise_tool(cx: &mut TestAppContext, status: &str) {
    let (view, cx) = setup(cx);
    let p = tool("running", "starting");
    let id = p
        .parts
        .iter()
        .find(|p| p.kind != "user")
        .unwrap()
        .id
        .clone();
    let step = leak(format!("agent-step:{id}"));
    let detail = leak(format!("agent-step-detail:{id}"));
    const TURN_LIVE: &str = "agent-row:row:turn-live:t";
    frame(&view, cx, p);
    assert!(
        cx.debug_bounds(TURN_LIVE).is_none(),
        "one tool line owns progress"
    );
    assert!(
        cx.debug_bounds(LIVE).is_none(),
        "live-tail must not duplicate the active turn-live header"
    );
    click(cx, step);
    assert!(cx.debug_bounds(detail).is_some());
    frame(&view, cx, tool("running", "starting\nmore"));
    assert!(cx.debug_bounds(detail).is_some());
    frame(&view, cx, tool(status, "starting\nmore\nfinished"));
    assert!(cx.debug_bounds(TURN_LIVE).is_none());
    assert!(cx.debug_bounds(LIVE).is_none());
    assert!(cx.debug_bounds(detail).is_some());
    click(cx, step);
    assert!(cx.debug_bounds(detail).is_none());
    click(cx, step);
    assert!(cx.debug_bounds(detail).is_some());
}
#[gpui::test]
fn expanded_tool_survives_output_and_remains_interactive_after_success(cx: &mut TestAppContext) {
    exercise_tool(cx, "completed");
}
#[gpui::test]
fn failed_tool_stays_inspectable_without_a_live_tail(cx: &mut TestAppContext) {
    exercise_tool(cx, "failed");
}

#[gpui::test]
fn cleared_history_does_not_reopen_a_tool_with_reused_ids(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let p = tool("completed", "old");
    let id = p
        .parts
        .iter()
        .find(|p| p.kind != "user")
        .unwrap()
        .id
        .clone();
    let detail = leak(format!("agent-step-detail:{id}"));
    frame(&view, cx, p);
    click(cx, leak(format!("agent-step:{id}")));
    assert!(cx.debug_bounds(detail).is_some());
    show(&view, AgentProjection::default(), cx);
    frame(&view, cx, tool("completed", "new"));
    assert!(cx.debug_bounds(detail).is_none());
}

#[gpui::test]
fn copying_another_message_restarts_feedback_and_keeps_markdown_exact(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let raw = "**second** `🐶`";
    // Only the last part of an answer has a footer: use distinct turns.
    frame(
        &view,
        cx,
        projected(vec![
            json!({"type":"assistant.completed","turnId":"first","itemId":"one","payload":{"text":"first"}}),
            json!({"type":"assistant.completed","turnId":"second","itemId":"two","payload":{"text":raw}}),
        ]),
    );
    let ids = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .map(|row| row.part_ids[0].clone())
            .collect::<Vec<_>>()
    });
    let selected = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            v.model.borrow().copied_part.as_ref().map(|p| p.0.clone())
        })
    };
    for (i, source) in ["first", raw].into_iter().enumerate() {
        click(cx, leak(format!("agent-assistant-copy:{}", ids[i])));
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(source)
        );
        advance(cx, 1000);
        assert_eq!(selected(cx), Some(ids[i].clone()));
    }
    advance(cx, 601);
    assert_eq!(selected(cx), None);
}

#[gpui::test]
fn copy_feedback_does_not_survive_reloading_a_different_message_in_the_same_slot(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    frame(&view, cx, answers(["one".into()]));
    let id = view.read_with(cx, |v, _| v.model.borrow().rows[0].part_ids[0].clone());
    click(cx, leak(format!("agent-assistant-copy:{id}")));
    assert!(view.read_with(cx, |v, _| v.model.borrow().copied_part.is_some()));
    frame(&view, cx, AgentProjection::default());
    frame(&view, cx, answers(["other".into()]));
    assert!(view.read_with(cx, |v, _| v.model.borrow().copied_part.is_none()));
}

fn scroll(view: &Entity<TranscriptView>, cx: &mut VisualTestContext) {
    let position = view.read_with(cx, |v, _| v.list.viewport_bounds()).center();
    cx.simulate_event(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(400.))),
        ..Default::default()
    });
    draw(cx);
    draw(cx);
    assert!(!view.read_with(cx, |v, _| v.following()));
}
fn history(n: usize) -> AgentProjection {
    answers(
        (0..n).map(|i| {
            format!("Message {i} 笔记\n\n**markdown** with a [link](https://example.com)")
        }),
    )
}

#[gpui::test]
fn resizing_while_reading_keeps_the_anchor_and_only_real_updates_count_as_unread(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    frame(&view, cx, history(60));
    scroll(&view, cx);
    let index = view.read_with(cx, |v, _| v.list.logical_scroll_top().item_ix);
    for width in [370., 900., 490.] {
        cx.simulate_resize(size(px(width), px(460.)));
        draw(cx);
        draw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 0);
        assert_eq!(
            view.read_with(cx, |v, _| v.list.logical_scroll_top().item_ix),
            index
        );
    }
    frame(&view, cx, history(62));
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 2);
    click(cx, "agent-jump-latest");
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 0);
    assert!(view.read_with(cx, |v, _| v.following()));
    frame(&view, cx, history(63));
    assert!(cx.debug_bounds("agent-jump-latest").is_none());
}

#[gpui::test]
fn a_reload_through_an_empty_frame_returns_to_latest_without_old_unread(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    frame(&view, cx, history(50));
    scroll(&view, cx);
    frame(&view, cx, history(51));
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 1);
    frame(&view, cx, AgentProjection::default());
    frame(&view, cx, history(30));
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 0);
    assert!(view.read_with(cx, |v, _| v.following()));
    assert!(cx.debug_bounds("agent-jump-latest").is_none());
}

#[gpui::test]
fn repeated_streaming_and_removal_release_gates_timers_and_row_disclosures(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = false);
    for round in 0..32 {
        let id = format!("turn-{round}");
        frame(
            &view,
            cx,
            projected(vec![
                json!({"type":"assistant.delta","turnId":id,"itemId":"answer","payload":{"delta":"hello 👋\n\n```rust\n"}}),
            ]),
        );
        advance(cx, 20);
        assert!(
            view.read_with(cx, |v, _| !v.model.borrow().stream_gates.is_empty()),
            "round {round}"
        );
        frame(&view, cx, AgentProjection::default());
        advance(cx, 300);
        view.read_with(cx, |v, _| {
            let model = v.model.borrow();
            assert!(
                model.stream_gates.is_empty()
                    && model.stream_text.is_empty()
                    && model.reveal_states.is_empty()
                    && model.unfold_states.is_empty(),
                "round {round}"
            );
            assert!(
                v.stream_frames.is_none(),
                "timer still armed in round {round}"
            );
            assert!(model.row_signatures.is_empty() && model.seen_parts.is_empty());
        });
    }
}

#[gpui::test]
fn jumping_after_a_thousand_messages_only_paints_the_visible_window(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    frame(&view, cx, history(1000));
    scroll(&view, cx);
    let calls = view.read_with(cx, |v, _| v.render_row_calls.clone());
    calls.set(0);
    click(cx, "agent-jump-latest");
    assert!(view.read_with(cx, |v, _| v.following()));
    let last = view.read_with(cx, |v, _| {
        v.model.borrow().rows.last().unwrap().row.id.clone()
    });
    assert!(cx.debug_bounds(leak(format!("agent-row:{last}"))).is_some());
    assert!(calls.get() < 120, "{} rows for a single jump", calls.get());
}

#[gpui::test]
fn appending_streamed_markdown_keeps_an_earlier_selection_copyable(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    let mut transcript = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(TranscriptView::new);
        transcript = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = transcript.unwrap();
    cx.simulate_resize(size(px(720.), px(620.)));
    let messages = |delta: &str| {
        projected(vec![
            json!({"type":"user.message","turnId":"a","itemId":"one","payload":{"text":"First 🐶"}}),
            json!({"type":"assistant.completed","turnId":"b","itemId":"two","payload":{"text":"Second 🐱"}}),
            json!({"type":"assistant.delta","turnId":"c","itemId":"live","payload":{"delta":delta}}),
        ])
    };
    frame(&view, cx, messages("**third**\n\n"));
    let rect = |cx: &mut VisualTestContext, i: usize| {
        let row = view.read_with(cx, |v, _| v.model.borrow().rows[i].row.id.clone());
        cx.debug_bounds(leak(format!("agent-row:{row}"))).unwrap()
    };
    let first = rect(cx, 0);
    let last = rect(cx, 1);
    let start = point(first.left() + px(4.), first.top() + px(4.));
    let end = point(last.right() - px(4.), last.bottom() - px(4.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.run_until_parked();
    draw(cx);
    let selected = view.read_with(cx, |v, cx| v.selection.selected_text(cx));
    assert!(
        selected.contains("First") && selected.contains("Second"),
        "{selected:?}: {first:?} -> {last:?}"
    );
    frame(
        &view,
        cx,
        messages("**third**\n\n```rust\nfn main() {}\n```\n"),
    );
    advance(cx, 100);
    cx.simulate_keystrokes("secondary-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(selected)
    );
}
