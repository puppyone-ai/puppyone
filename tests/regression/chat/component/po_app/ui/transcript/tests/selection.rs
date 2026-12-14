//! Regression tests for single-handle transcript selection inside `.cached()`
//! hosts, focus handoff, multi-click hit testing, shortcuts, and virtual scroll.
use super::*;
use core::prelude::v1::test;

struct CachedTranscriptHarness {
    transcript: Entity<TranscriptView>,
    sibling_focus: FocusHandle,
}

impl Render for CachedTranscriptHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut cached_style = StyleRefinement::default();
        cached_style.size.width = Some(relative(1.).into());
        cached_style.size.height = Some(relative(1.).into());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.transcript.clone().cached(cached_style)),
            )
            .child(
                div()
                    .id("sibling-composer")
                    .h(px(40.))
                    .track_focus(&self.sibling_focus)
                    .key_context("TextInput")
                    .on_action(cx.listener(|_, _: &crate::ui::input::Copy, _, _| {
                        // Mimics Composer's empty TextInput swallowing Copy if focus never moved.
                    })),
            )
    }
}

#[gpui::test]
fn drag_selection_inside_cached_host_repaints_focuses_and_copies_across_messages(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    crate::localization::set_current("en");

    let mut transcript_slot = None;
    let mut sibling_focus_slot = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        let sibling_focus = cx.focus_handle();
        transcript_slot = Some(transcript.clone());
        sibling_focus_slot = Some(sibling_focus.clone());
        let harness = cx.new(|_| CachedTranscriptHarness {
            transcript,
            sibling_focus,
        });
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let view = transcript_slot.unwrap();
    let sibling_focus = sibling_focus_slot.unwrap();
    cx.simulate_resize(size(px(820.), px(900.)));

    // 1. User message bubble
    // 2. Assistant message with 12 paragraphs (>10 blocks, proving no document_order collision)
    //    plus a fenced Rust code block
    // 3. Second assistant message
    let mut md_blocks = (1..=12)
        .map(|i| format!("Paragraph {i:02} content line"))
        .collect::<Vec<_>>()
        .join("\n\n");
    md_blocks.push_str("\n\n```rust\nlet answer = 42;\n```");
    md_blocks.push_str("\n\n$$F(n)=F(n-1)+F(n-2)$$\n\n其中 $F(0)=0$，$F(1)=1$。");

    let projection = projected(vec![
        json!({"type": "user.message", "turnId": "t1", "itemId": "u1", "payload": {"text": "User prompt text"}}),
        json!({"type": "assistant.completed", "turnId": "t1", "itemId": "a1", "payload": {"text": md_blocks}}),
        json!({"type": "assistant.completed", "turnId": "t2", "itemId": "a2", "payload": {"text": "Final assistant reply"}}),
    ]);
    show(&view, projection, cx);
    draw(cx);

    // Initially Composer / sibling input holds focus.
    cx.update(|window, cx| sibling_focus.focus(window, cx));
    draw(cx);
    assert!(
        cx.update(|window, _| sibling_focus.is_focused(window)),
        "sibling starts focused"
    );

    let rows: Vec<String> = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .map(|r| r.row.id.clone())
            .collect()
    });
    assert_eq!(rows.len(), 3);
    let user_row = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[0])))
        .expect("user row bounds");
    let final_row = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[2])))
        .expect("final assistant row bounds");

    // Drag across all three rows (user bubble -> 12 markdown paragraphs -> code block -> final reply).
    let start = point(user_row.origin.x + px(4.), user_row.origin.y + px(4.));
    let end = point(final_row.right() - px(4.), final_row.bottom() - px(4.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.run_until_parked();
    draw(cx);

    assert!(
        view.read_with(cx, |v, cx| v.selection.has_selection(cx)),
        "drag across transcript must produce an active selection inside a .cached() host"
    );
    assert!(
        cx.update(|window, cx| view.read(cx).focus.is_focused(window)),
        "selecting text must move focus from sibling input to TranscriptView"
    );

    let selected = view.read_with(cx, |v, cx| v.selection.selected_text(cx));
    // Reflow the selected messages without losing the document range.
    view.update(cx, |v, cx| {
        v.set_skin(crate::features::ui_templates::studio_skin(), cx)
    });
    draw(cx);
    assert!(view.read_with(cx, |v, cx| v.selection.has_selection(cx)));

    assert_eq!(
        view.read_with(cx, |v, cx| v.selection.selected_text(cx)),
        selected
    );
    // Cmd+C copies user bubble, all 12 markdown paragraphs in order, code block, and final reply.
    cx.simulate_keystrokes("secondary-c");
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("clipboard should contain copied transcript text");
    assert!(
        copied.contains("User prompt text"),
        "user bubble must be selectable and copied: {copied:?}"
    );
    assert!(
        copied.contains("Paragraph 01 content line")
            && copied.contains("Paragraph 12 content line"),
        "all markdown paragraphs must copy in order: {copied:?}"
    );
    assert!(
        copied.contains("let answer = 42;"),
        "fenced code block body must be selectable and copied: {copied:?}"
    );
    assert!(
        copied.contains("$$F(n)=F(n-1)+F(n-2)$$\n其中 $F(0)=0$，$F(1)=1$。"),
        "math must copy as TeX across a template reflow, not fallback glyphs or spacers: {copied:?}"
    );
    assert!(
        copied.contains("Final assistant reply"),
        "subsequent message must copy after >10-block message: {copied:?}"
    );
    assert!(
        copied.find("Paragraph 12 content line").unwrap()
            < copied.find("Final assistant reply").unwrap(),
        "reading order must never collide across messages: {copied:?}"
    );

    // Return to the geometry used for the original pointer hit tests below.
    view.update(cx, |v, cx| {
        v.set_skin(crate::features::ui_templates::official(), cx)
    });
    draw(cx);
    assert_eq!(
        view.read_with(cx, |v, cx| v.selection.selected_text(cx)),
        selected
    );
    let final_row = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[2])))
        .expect("final assistant row after restoring the official template");

    // Escape clears the selection cleanly without re-entrancy panics.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        !view.read_with(cx, |v, cx| v.selection.has_selection(cx)),
        "Escape should clear active transcript selection"
    );

    // Double-clicking a word selects that word via hit_runs.
    let word_pos = point(final_row.origin.x + px(95.), final_row.origin.y + px(12.));
    cx.simulate_event(MouseDownEvent {
        position: word_pos,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(word_pos, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_keystrokes("secondary-c");
    let double_clicked = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default();
    assert!(
        matches!(double_clicked.as_str(), "Final" | "assistant" | "reply"),
        "double-clicking a word should select a single word: {double_clicked:?}"
    );

    // Triple-clicking selects the entire line.
    cx.simulate_event(MouseDownEvent {
        position: word_pos,
        button: MouseButton::Left,
        click_count: 3,
        ..Default::default()
    });
    cx.simulate_mouse_up(word_pos, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_keystrokes("secondary-c");
    let triple_clicked = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default();
    assert_eq!(
        triple_clicked, "Final assistant reply",
        "triple-clicking should select the whole line"
    );

    // SelectAll + Copy copies every row even without a mouse drag.
    cx.simulate_keystrokes("secondary-a");
    draw(cx);
    cx.simulate_keystrokes("secondary-c");
    let copied_all = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("SelectAll + Copy should populate clipboard");
    assert!(
        copied_all.contains("User prompt text")
            && copied_all.contains("let answer = 42;")
            && copied_all.contains("Final assistant reply"),
        "SelectAll must copy the entire transcript: {copied_all:?}"
    );
}

#[gpui::test]
fn cross_scroll_selection_stays_alive_and_copies_offscreen_rows(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    crate::localization::set_current("en");

    let mut transcript_slot = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        transcript_slot = Some(transcript.clone());
        gpui_kit::base::Root::new(transcript, window, cx)
    });
    let view = transcript_slot.unwrap();
    cx.simulate_resize(size(px(640.), px(260.)));

    show(
        &view,
        answers((0..30).map(|i| format!("Row {i:02} unique message text"))),
        cx,
    );
    draw(cx);

    // Scroll to the top so early rows are visible.
    view.update(cx, |v, cx| {
        v.list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
        cx.notify();
    });
    draw(cx);
    draw(cx);

    let rows: Vec<String> = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .map(|r| r.row.id.clone())
            .collect()
    });
    let row0 = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[0])))
        .expect("row 0 visible at top");
    let row2 = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[2])))
        .expect("row 2 visible at top");

    // Drag across rows 0..=2 so both boundaries are captured.
    let start = point(row0.origin.x + px(4.), row0.origin.y + px(4.));
    let end = point(row2.right() - px(4.), row2.bottom() - px(4.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.run_until_parked();
    draw(cx);

    assert!(view.read_with(cx, |v, cx| v.selection.has_selection(cx)));

    // Scroll far down so rows 0..=2 are completely unmounted by the virtualized List.
    view.update(cx, |v, cx| {
        v.list.scroll_to_end();
        cx.notify();
    });
    draw(cx);
    draw(cx);

    assert!(
        cx.debug_bounds(leak(format!("agent-row:{}", rows[0])))
            .is_none(),
        "row 0 must be scrolled offscreen by virtualization"
    );
    assert!(
        view.read_with(cx, |v, cx| v.selection.has_selection(cx)),
        "scrolling selected rows out of the virtualized List must not drop selection"
    );

    cx.simulate_keystrokes("secondary-c");
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("copying offscreen selection must succeed");
    assert!(
        copied.contains("Row 00 unique message text")
            && copied.contains("Row 01 unique message text")
            && copied.contains("Row 02 unique message text"),
        "offscreen selection must preserve all selected rows: {copied:?}"
    );
    assert!(
        !copied.contains("Row 03 unique message text"),
        "offscreen selection must not leak unselected rows: {copied:?}"
    );
}

/// Selection starts in selectable text only: a press on the app's chrome
/// (here the composer strip below the transcript; in the window a pane's
/// grip, a divider or a title bar) never selects, even when the drag that
/// follows crosses the transcript.
#[gpui::test]
fn a_drag_from_outside_the_text_selects_nothing(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let mut transcript_slot = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        transcript_slot = Some(transcript.clone());
        let sibling_focus = cx.focus_handle();
        let harness = cx.new(|_| CachedTranscriptHarness {
            transcript,
            sibling_focus,
        });
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let view = transcript_slot.unwrap();
    cx.simulate_resize(size(px(820.), px(600.)));
    let projection = projected(vec![
        json!({"type": "user.message", "turnId": "t1", "itemId": "u1", "payload": {"text": "User prompt text"}}),
        json!({"type": "assistant.completed", "turnId": "t1", "itemId": "a1", "payload": {"text": "Final assistant reply"}}),
    ]);
    show(&view, projection, cx);
    draw(cx);
    let rows: Vec<String> = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .map(|r| r.row.id.clone())
            .collect()
    });
    let first = cx
        .debug_bounds(leak(format!("agent-row:{}", rows[0])))
        .expect("first row bounds");
    // The 40px strip below the transcript (600px tall window).
    let outside = point(px(410.), px(580.));
    let over_text = point(first.origin.x + px(8.), first.origin.y + px(8.));
    cx.simulate_mouse_down(outside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(over_text, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(over_text, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert!(
        !view.read_with(cx, |v, cx| v.selection.has_selection(cx)),
        "a press outside the text must not select it"
    );
}
