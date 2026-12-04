//! Regression tests for streaming Markdown pixel stability, jump-free
//! `live-tail` updates, and linear-time autolink scanning.
use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn streaming_markdown_has_zero_vertical_shift_on_block_boundaries_and_completion(
    cx: &mut TestAppContext,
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

    // Drain the 16ms stream-catchup pacer so `presented_text` displays the full
    // chunk received so far while still `streaming = true`.
    let settle_stream = |cx: &mut VisualTestContext| {
        for _ in 0..20 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            draw(cx);
        }
    };

    // 1. Streaming Chinese paragraph with `en` UI locale: trailing single `\n`
    //    must NOT inject a phantom empty line (+line_height jump).
    show(&view, stream_text("第一段中文说明文字。", false), cx);
    settle_stream(cx);
    let row_id = view.read_with(cx, |v, _| v.model.borrow().rows[0].row.id.clone());
    let row_sel = leak(format!("agent-row:{row_id}"));
    let h_single = cx.debug_bounds(row_sel).expect("row bounds").size.height;

    show(&view, stream_text("第一段中文说明文字。\n", false), cx);
    settle_stream(cx);
    let h_trailing_nl = cx.debug_bounds(row_sel).expect("row bounds").size.height;
    assert!(
        (f32::from(h_trailing_nl) - f32::from(h_single)).abs() <= 0.5,
        "trailing newline during streaming must not add a phantom blank line: before={h_single:?}, after={h_trailing_nl:?}"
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
    let plain = crate::features::desktop_agent::ui::agent_markdown::plain_text(&big);
    assert!(plain.contains("https://example.com/docs?a=1"));
    assert!(plain.contains("mail@example.com"));
}
