//! Regression tests for streaming Markdown pixel stability, jump-free
//! `live-tail` updates, and linear-time autolink scanning.
use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn streaming_markdown_has_zero_vertical_shift_on_block_boundaries_and_completion(
    cx: &mut TestAppContext,
) {
    check_stable_stream(cx, None);
}

#[gpui::test]
fn studio_stream_stays_stable_through_partial_code_fence_and_completion(cx: &mut TestAppContext) {
    check_stable_stream(cx, Some(crate::features::ui_templates::studio_skin()));
}
#[gpui::test]
fn afterglow_stream_keeps_row_height_and_identity_after_completion(cx: &mut TestAppContext) {
    check_stable_stream(cx, Some(crate::features::ui_templates::afterglow_skin()));
}
fn check_stable_stream(
    cx: &mut TestAppContext,
    skin: Option<std::sync::Arc<crate::features::ui_templates::Skin>>,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.simulate_resize(size(px(760.), px(720.)));

    let stream_text = |text: &str, completed: bool| {
        if completed {
            projected(vec![
                json!({"type": "assistant.completed", "turnId": "t1", "itemId": "m1", "payload": {"text": text}}),
            ])
        } else {
            projected(vec![
                json!({"type": "assistant.delta", "turnId": "t1", "itemId": "m1", "payload": {"delta": text}}),
            ])
        }
    };

    // Drain the 16ms paragraph gate so `presented_text` shows every finished
    // paragraph received so far while still `streaming = true`.
    let settle_stream = |cx: &mut VisualTestContext| {
        for _ in 0..20 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            draw(cx);
        }
    };

    // 1. Streaming Chinese paragraph with `en` UI locale: the finished
    //    paragraph's trailing `\n` must NOT inject a phantom empty line, and the
    //    next, unfinished paragraph stays hidden without moving anything.
    show(&view, stream_text("第一段中文说明文字。\n", false), cx);
    settle_stream(cx);
    let row_id = view.read_with(cx, |v, _| v.model.borrow().rows[0].row.id.clone());
    if let Some(skin) = skin {
        view.update(cx, |s, cx| s.set_skin(skin, cx));
        draw(cx);
        assert!(cx.debug_bounds("agent-template-indicator").is_some());
        assert_eq!(
            row_id,
            view.read_with(cx, |v, _| v.model.borrow().rows[0].row.id.clone())
        );
    }
    let row_sel = leak(format!("agent-row:{row_id}"));
    let h_single = cx.debug_bounds(row_sel).expect("row bounds").size.height;

    show(
        &view,
        stream_text("第一段中文说明文字。\n第二段还在", false),
        cx,
    );
    settle_stream(cx);
    let h_unfinished_next = cx.debug_bounds(row_sel).expect("row bounds").size.height;
    assert!(
        (f32::from(h_unfinished_next) - f32::from(h_single)).abs() <= 0.5,
        "an unfinished paragraph stays hidden: before={h_single:?}, after={h_unfinished_next:?}"
    );

    // 2. Partial closing code fence (`\n``) while streaming must render cleanly
    //    without shifting height once the closing fence completes and turn finishes.
    let partial_fence =
        "第一段中文说明文字。\n\n- 列表第一项\n- 列表第二项\n\n```rust\nfn demo() {}\n``";
    let complete_md =
        "第一段中文说明文字。\n\n- 列表第一项\n- 列表第二项\n\n```rust\nfn demo() {}\n```";
    show(&view, stream_text(partial_fence, false), cx);
    settle_stream(cx);
    let h_partial_fence = cx.debug_bounds(row_sel).expect("row bounds").size.height;

    show(&view, stream_text(complete_md, false), cx);
    settle_stream(cx);
    let h_streaming_full = cx.debug_bounds(row_sel).expect("row bounds").size.height;

    show(&view, stream_text(complete_md, true), cx);
    let h_completed = cx.debug_bounds(row_sel).expect("row bounds").size.height;

    assert!(
        (f32::from(h_partial_fence) - f32::from(h_completed)).abs() <= 0.5,
        "partial closing fence height must match completed height: partial={h_partial_fence:?}, completed={h_completed:?}"
    );
    assert!(
        (f32::from(h_streaming_full) - f32::from(h_completed)).abs() <= 0.5,
        "transitioning streaming=true -> streaming=false must cause zero vertical shift: streaming={h_streaming_full:?}, completed={h_completed:?}"
    );
}

#[gpui::test]
fn live_tail_disappearance_does_not_reset_scroll_when_scrolled_up(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.simulate_resize(size(px(640.), px(300.)));

    let mut events: Vec<_> = (0..35)
        .map(|i| {
            json!({
                "type": "assistant.completed",
                "turnId": format!("turn-{i}"),
                "itemId": format!("item-{i}"),
                "payload": {"text": format!("Message {i}\n\nSecond paragraph of message {i}")}
            })
        })
        .collect();
    events.push(
        json!({"type": "turn.started", "turnId": "turn-live", "payload": {"prompt": "Next"}}),
    );

    let projection_working = projected(events.clone());
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection: projection_working,
                working: true,
                runtime_label: "Codex".into(),
                ..Default::default()
            },
            cx,
        );
    });
    draw(cx);
    draw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v
            .model
            .borrow()
            .row_signatures
            .last()
            .map(|(id, _)| id.clone()))
            .as_deref(),
        Some("live-tail"),
        "live-tail row must be mounted while working"
    );

    // Scroll up away from the bottom.
    let middle = view.read_with(cx, |v, _| v.list.viewport_bounds()).center();
    cx.simulate_event(ScrollWheelEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(320.))),
        ..Default::default()
    });
    draw(cx);
    assert!(!view.read_with(cx, |v, _| v.following()));
    let before_top = view.read_with(cx, |v, _| v.list.logical_scroll_top());
    assert!(before_top.item_ix > 0, "scrolled mid-list: {before_top:?}");

    view.update(cx, |v, cx| {
        v.set_skin(crate::features::ui_templates::studio_skin(), cx)
    });
    draw(cx);
    draw(cx);
    let themed = view.read_with(cx, |v, _| v.list.logical_scroll_top());
    assert_eq!(
        (before_top.item_ix, before_top.offset_in_item),
        (themed.item_ix, themed.offset_in_item),
        "restyling a scrolled conversation must preserve its anchor"
    );
    assert!(!view.read_with(cx, |v, _| v.following()));

    // Now the live-tail disappears (working becomes false -> next.len() < previous.len()).
    let projection_idle = projected(events);
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection: projection_idle,
                working: false,
                runtime_label: "Codex".into(),
                ..Default::default()
            },
            cx,
        );
    });
    draw(cx);

    let after_top = view.read_with(cx, |v, _| v.list.logical_scroll_top());
    assert_eq!(
        (after_top.item_ix, after_top.offset_in_item),
        (before_top.item_ix, before_top.offset_in_item),
        "live-tail removal must splice only the tail instead of resetting scroll to item 0"
    );
}

#[test]
fn markdown_autolink_and_plain_text_handle_large_input_linearly() {
    let mut big = "plain text without links ".repeat(2_000);
    big.push_str("see https://example.com/docs?a=1 and mail@example.com for details.");
    let plain = crate::features::chat_session::ui::markdown::plain_text(&big);
    assert!(plain.contains("https://example.com/docs?a=1"));
    assert!(plain.contains("mail@example.com"));
}

#[gpui::test]
fn streaming_inline_auto_heal_and_table_completion_have_zero_vertical_shift(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.simulate_resize(size(px(720.), px(720.)));

    let stream_text = |text: &str, completed: bool| {
        if completed {
            projected(vec![
                json!({"type": "assistant.completed", "turnId": "t1", "itemId": "m1", "payload": {"text": text}}),
            ])
        } else {
            projected(vec![
                json!({"type": "assistant.delta", "turnId": "t1", "itemId": "m1", "payload": {"delta": text}}),
            ])
        }
    };
    let settle_stream = |cx: &mut VisualTestContext| {
        for _ in 0..24 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            draw(cx);
        }
    };

    // A line still streaming an incomplete link with a very long URL never
    // shows (raw URL text cannot wrap): only the finished line above it does.
    show(&view, stream_text("第一行写完了。\n", false), cx);
    settle_stream(cx);
    let row_id = view.read_with(cx, |v, _| v.model.borrow().rows[0].row.id.clone());
    let row_sel = leak(format!("agent-row:{row_id}"));
    let h_first_line = cx
        .debug_bounds(row_sel)
        .expect("first line bounds")
        .size
        .height;
    let partial_link = "第一行写完了。\n参考 [架构文档](https://example.com/very/long/path/that/would/definitely/wrap/multiple/lines/if/exposed/raw/during/streaming/a/b/c/d/e/f";
    show(&view, stream_text(partial_link, false), cx);
    settle_stream(cx);
    let h_partial_link = cx
        .debug_bounds(row_sel)
        .expect("partial link bounds")
        .size
        .height;
    assert!(
        (f32::from(h_partial_link) - f32::from(h_first_line)).abs() <= 0.5,
        "the unfinished line with a raw URL stays hidden: first={h_first_line:?}, partial={h_partial_link:?}"
    );
    show(
        &view,
        stream_text(
            "第一行写完了。\n参考 [架构文档](https://example.com/doc)",
            true,
        ),
        cx,
    );
    let h_closed_link = cx
        .debug_bounds(row_sel)
        .expect("closed link bounds")
        .size
        .height;
    assert!(
        h_closed_link > h_partial_link,
        "the finished link line shows on completion"
    );

    // Streaming bold + GFM table (every paragraph finished) -> settled must
    // have <= 0.5px shift.
    let full_table_md = "第一段说明。\n\n| 指标 | 状态 |\n| --- | --- |\n| 延迟 | 极低 |\n| 稳定性 | 正常 |\n\n最后一句 **重点总结**";
    show(&view, stream_text(&format!("{full_table_md}\n"), false), cx);
    settle_stream(cx);
    let h_streaming = cx
        .debug_bounds(row_sel)
        .expect("streaming table bounds")
        .size
        .height;

    show(&view, stream_text(full_table_md, true), cx);
    let h_settled = cx
        .debug_bounds(row_sel)
        .expect("settled table bounds")
        .size
        .height;
    assert!(
        (f32::from(h_streaming) - f32::from(h_settled)).abs() <= 0.5,
        "streaming table + inline markdown -> settled must have zero vertical shift: streaming={h_streaming:?}, settled={h_settled:?}"
    );
}

#[gpui::test]
fn unread_counter_counts_distinct_parts_not_deltas_or_live_ticks(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.simulate_resize(size(px(640.), px(280.)));

    let mut events: Vec<_> = (0..28)
        .map(|i| {
            json!({
                "type": "assistant.completed",
                "turnId": format!("turn-{i}"),
                "itemId": format!("item-{i}"),
                "payload": {"text": format!("Message {i}\n\nBody paragraph for message {i}.")}
            })
        })
        .collect();
    events.push(
        json!({"type": "turn.started", "turnId": "turn-live", "payload": {"prompt": "Stream"}}),
    );
    events.push(json!({
        "type": "assistant.delta",
        "turnId": "turn-live",
        "itemId": "stream-m1",
        "payload": {"delta": "Start "}
    }));

    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection: projected(events.clone()),
                working: true,
                runtime_label: "Codex".into(),
                ..Default::default()
            },
            cx,
        );
    });
    draw(cx);
    draw(cx);

    // Scroll up away from the bottom.
    let middle = view.read_with(cx, |v, _| v.list.viewport_bounds()).center();
    cx.simulate_event(ScrollWheelEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(360.))),
        ..Default::default()
    });
    draw(cx);
    assert!(!view.read_with(cx, |v, _| v.following()));

    // Emit 35 streaming deltas to the SAME assistant part + advance live clock
    // past several 1s ticks: unread must remain 1, NEVER ballooning to 35 or 99.
    for step in 0..35 {
        events.push(json!({
            "type": "assistant.delta",
            "turnId": "turn-live",
            "itemId": "stream-m1",
            "payload": {"delta": format!("word{step} ")}
        }));
        view.update(cx, |v, cx| {
            v.set_input(
                TranscriptInput {
                    projection: projected(events.clone()),
                    working: true,
                    runtime_label: "Codex".into(),
                    ..Default::default()
                },
                cx,
            );
        });
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(2_500));
    cx.run_until_parked();
    draw(cx);

    assert_eq!(
        view.read_with(cx, |v, _| v.scroll.unread()),
        1,
        "repeated deltas on one streaming message + live timer ticks must count as 1 unread"
    );

    // A second distinct message arrives -> unread becomes 2.
    events.push(json!({
        "type": "assistant.completed",
        "turnId": "turn-live",
        "itemId": "stream-m2",
        "payload": {"text": "Second distinct reply."}
    }));
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection: projected(events.clone()),
                working: false,
                runtime_label: "Codex".into(),
                ..Default::default()
            },
            cx,
        );
    });
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 2);

    // Following latest clears unread cleanly.
    view.update(cx, |v, _| v.follow_latest());
    assert_eq!(view.read_with(cx, |v, _| v.scroll.unread()), 0);
    assert!(view.read_with(cx, |v, _| v.model.borrow().unread_parts.is_empty()));
}

#[gpui::test]
fn a_streaming_answer_shows_whole_paragraphs_and_settles_without_leaking_timers(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = false);
    cx.simulate_resize(size(px(720.), px(480.)));

    // Seed with an existing turn so `seeded == true`.
    let seed_events = vec![
        json!({"type": "turn.started", "turnId": "t0", "payload": {"prompt": "Hi"}}),
        json!({"type": "assistant.completed", "turnId": "t0", "itemId": "m0", "payload": {"text": "Ready."}}),
    ];
    show(&view, projected(seed_events.clone()), cx);

    // A brand-new live answer: one finished paragraph and the start of the next.
    let mut live_events = seed_events;
    let first = "第一段已经写完了，它应该整段出现。\n";
    let streamed = format!("{first}第二段还没写完");
    live_events
        .push(json!({"type": "turn.started", "turnId": "t1", "payload": {"prompt": "Explain"}}));
    live_events.push(json!({
        "type": "assistant.delta",
        "turnId": "t1",
        "itemId": "m1",
        "payload": {"delta": streamed}
    }));
    show(&view, projected(live_events.clone()), cx);

    let part_id = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .parts
            .iter()
            .find(|(_, p)| p.kind == "assistant" && p.streaming)
            .map(|(id, _)| id.clone())
            .expect("streaming assistant part")
    });
    let displayed = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            v.model
                .borrow()
                .stream_text
                .get(&part_id)
                .cloned()
                .unwrap_or_default()
        })
    };
    assert_eq!(displayed(cx), "", "a new answer starts empty");
    assert!(view.read_with(cx, |v, _| v.stream_frames.is_some()));

    // One frame later the whole first paragraph shows at once, blooming in.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(20));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(displayed(cx), first);
    assert!(
        view.read_with(cx, |v, _| {
            let mut m = v.model.borrow_mut();
            let now = m.reveal_clock_ms;
            m.reveal_states
                .get_mut(&part_id)
                .is_some_and(|s| s.has_active(now))
        }),
        "the newly shown paragraph has an active 220ms ink reveal span"
    );

    // The unfinished second paragraph stays hidden frame after frame.
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        draw(cx);
    }
    assert_eq!(displayed(cx), first);

    // Completing the answer shows everything; reveal state and timers settle.
    let finished = format!("{first}第二段也写完了。");
    live_events.push(json!({
        "type": "assistant.completed",
        "turnId": "t1",
        "itemId": "m1",
        "payload": {"text": finished}
    }));
    show(&view, projected(live_events), cx);
    for _ in 0..25 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        draw(cx);
    }
    assert!(
        view.read_with(cx, |v, _| v.model.borrow().reveal_states.is_empty()),
        "completed message must release reveal state once 220ms bloom finishes"
    );
    assert!(
        view.read_with(cx, |v, _| v.model.borrow().stream_gates.is_empty()),
        "a finished answer drops its paragraph gate"
    );
    assert!(
        view.read_with(cx, |v, _| v.stream_frames.is_none()),
        "60Hz stream frames must stop once text and ink reveal settle"
    );
}

#[gpui::test]
fn chat_code_block_has_no_vertical_scroll_trap_and_locks_horizontal_axis(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.simulate_resize(size(px(680.), px(420.)));

    let wide_line = "const chat_wide_code_identifier = ".to_owned() + &"z".repeat(180) + ";";
    let mut code = format!("{wide_line}\n");
    for i in 1..40 {
        code.push_str(&format!("let step_{i:02} = {i};\n"));
    }
    let mut events: Vec<_> = (0..4)
        .map(|i| {
            json!({
                "type": "assistant.completed",
                "turnId": format!("turn-{i}"),
                "itemId": format!("item-{i}"),
                "payload": {"text": format!("Earlier message {i}\n\nParagraph {i}.")}
            })
        })
        .collect();
    events.push(json!({
        "type": "assistant.completed",
        "turnId": "turn-code",
        "itemId": "item-code",
        "payload": {"text": format!("Here is the snippet:\n\n```rust\n{code}```\n\nDone.")}
    }));

    show(&view, projected(events), cx);
    draw(cx);

    let scroll_bounds = cx
        .debug_bounds("agent-code-scroll")
        .expect("chat code block scrollport");
    let content_bounds = cx
        .debug_bounds("agent-code-scroll-content")
        .expect("chat code block content");

    // 40-line code block expands naturally (> 500px) instead of clamping at 360px.
    assert!(
        f32::from(scroll_bounds.size.height) > 500.0,
        "chat code block must expand naturally with transcript (no 360px vertical trap): got {:?}",
        scroll_bounds.size.height
    );
    assert!(
        f32::from(content_bounds.size.width) > f32::from(scroll_bounds.size.width) + 150.0,
        "wide code line must overflow horizontally ({:?} > {:?})",
        content_bounds.size.width,
        scroll_bounds.size.width
    );

    let initial_x = content_bounds.origin.x;
    let visible_code_pt = point(scroll_bounds.center().x, px(210.));

    // 1. Vertical scroll wheel over the wide code block scrolls the transcript
    //    and leaves the code block's horizontal origin untouched (0px drift).
    let before_y = view.read_with(cx, |v, _| v.list.scroll_px_offset_for_scrollbar().y);
    cx.simulate_event(ScrollWheelEvent {
        position: visible_code_pt,
        delta: ScrollDelta::Pixels(point(px(0.), px(140.))),
        ..Default::default()
    });
    draw(cx);
    let after_y = view.read_with(cx, |v, _| v.list.scroll_px_offset_for_scrollbar().y);
    assert_ne!(
        before_y, after_y,
        "vertical wheel over chat code block must scroll the transcript"
    );
    let x_after_vert = cx
        .debug_bounds("agent-code-scroll-content")
        .expect("chat code block content after vertical scroll")
        .origin
        .x;
    assert_eq!(
        x_after_vert, initial_x,
        "vertical wheel over chat code block must NEVER drift code horizontally"
    );

    // 2. Intentional horizontal swipe over the wide code block pans the code
    //    block horizontally without moving the transcript vertically.
    let y_before_horiz = view.read_with(cx, |v, _| v.list.scroll_px_offset_for_scrollbar().y);
    cx.simulate_event(ScrollWheelEvent {
        position: visible_code_pt,
        delta: ScrollDelta::Pixels(point(px(-70.), px(-2.))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    });
    cx.simulate_event(ScrollWheelEvent {
        position: visible_code_pt,
        delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
        touch_phase: TouchPhase::Ended,
        ..Default::default()
    });
    draw(cx);
    let x_after_horiz = cx
        .debug_bounds("agent-code-scroll-content")
        .expect("chat code block content after horizontal pan")
        .origin
        .x;
    assert!(
        (f32::from(initial_x - x_after_horiz) - 70.0).abs() <= 1.0,
        "horizontal swipe should pan chat code block ~70px (initial={initial_x:?}, after={x_after_horiz:?})"
    );
    let y_after_horiz = view.read_with(cx, |v, _| v.list.scroll_px_offset_for_scrollbar().y);
    assert_eq!(
        y_after_horiz, y_before_horiz,
        "horizontal pan inside chat code block must not scroll transcript vertically"
    );
}
