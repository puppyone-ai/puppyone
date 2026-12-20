//! Performance & correctness guardrails for the cached `TranscriptListView`,
//! sibling `JumpLatestOverlay` (fading scrollbar + top fade + jump pill), and
//! L3 `RichText` `TextLayout` caching inside [`ChatSessionShell`].
use super::*;
use crate::features::chat_session::ChatSessionShell;
use crate::ui::rich_text::{reset_text_layout_cache_stats, text_layout_cache_stats};
use core::prelude::v1::test;

struct ShellTranscriptHarness {
    transcript: Entity<TranscriptView>,
    dock_counter: usize,
    dock_height: f32,
    banner: bool,
}

impl Render for ShellTranscriptHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ChatSessionShell::new(self.transcript.clone())
            .dock_banners(if self.banner {
                vec![div().h(px(40.)).child("Confirm").into_any_element()]
            } else {
                Vec::new()
            })
            .footer(Some(
                div()
                    .h(px(self.dock_height))
                    .block_mouse_except_scroll()
                    .child(format!("Draft tick {}", self.dock_counter))
                    .into_any_element(),
            ))
            .build(cx)
    }
}

fn populate_long_session(count: usize) -> SessionActor {
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for i in 0..count {
        let text = if i % 4 == 0 {
            format!(
                "Turn {i} summary with keyword AlphaBeta{i}.\n\n| Metric | Value |\n| --- | --- |\n| Latency | {i} ms |\n| Rows | 120 |\n"
            )
        } else if i % 4 == 2 {
            format!(
                "Turn {i} code snippet for keyword AlphaBeta{i}:\n\n```rust\nfn step_{i}(x: usize) -> usize {{ x + {i} }}\n```\n"
            )
        } else {
            format!("Turn {i} plain reply containing keyword AlphaBeta{i} for scroll verification.")
        };
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "s-scroll-fast".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event: json!({
                    "type": "assistant.completed",
                    "turnId": format!("t-{i}"),
                    "itemId": format!("a-{i}"),
                    "payload": { "text": text }
                }),
            })
            .unwrap();
    }
    actor
}

#[gpui::test]
fn overlay_and_shell_redraws_do_not_rerender_cached_transcript_list(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    let mut transcript_slot = None;
    let mut harness_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        transcript_slot = Some(transcript.clone());
        let harness = cx.new(|_| ShellTranscriptHarness {
            transcript,
            dock_counter: 0,
            dock_height: 40.,
            banner: false,
        });
        harness_slot = Some(harness.clone());
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let transcript = transcript_slot.unwrap();
    let harness = harness_slot.unwrap();
    cx.simulate_resize(size(px(820.), px(640.)));
    let actor = populate_long_session(40);
    present(&transcript, &actor, cx);
    draw(cx);

    let counter = transcript.read_with(cx, |v, _| v.render_row_calls.clone());
    let overlay_id = transcript.read_with(cx, |v, _| v.jump_latest.entity_id());
    counter.set(0);

    // 1. Simulate 10 composer/dock redraws (typing, cursor blink, status update):
    //    `TranscriptListView.cached(fill())` must reuse prepaint/paint with 0 row renders.
    for tick in 1..=10 {
        harness.update(cx, |h, cx| {
            h.dock_counter = tick;
            cx.notify();
        });
        draw(cx);
    }
    assert_eq!(
        counter.get(),
        0,
        "composer/dock redraws must not re-render cached transcript list rows"
    );

    // 2. Simulate 10 scrollbar fade / JumpLatest overlay redraws:
    //    `TranscriptListView.cached(fill())` must still execute 0 row renders.
    for _ in 0..10 {
        cx.update(|_, cx| cx.notify(overlay_id));
        draw(cx);
    }
    assert_eq!(
        counter.get(),
        0,
        "scrollbar fade and JumpLatestOverlay redraws must not re-render cached transcript list rows"
    );
}

#[gpui::test]
fn floating_composer_keeps_the_tail_clear_and_scrolls_to_the_pane_edge(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        let harness = cx.new(|_| ShellTranscriptHarness {
            transcript: transcript.clone(),
            dock_counter: 0,
            dock_height: 90.,
            banner: false,
        });
        slot = Some((transcript, harness.clone()));
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let (transcript, harness) = slot.unwrap();
    cx.simulate_resize(size(px(860.), px(620.)));
    present(&transcript, &populate_long_session(40), cx);
    let list = transcript.read_with(cx, |v, _| v.list.clone());
    let mut last_top = px(0.);
    for height in [90., 180., 90.] {
        harness.update(cx, |h, cx| {
            h.dock_height = height;
            cx.notify();
        });
        draw(cx);
        draw(cx);
        let panel = cx.debug_bounds("agent-chat-panel").unwrap();
        let dock = cx.debug_bounds("agent-dock").unwrap();
        let last = list.bounds_for_item(list.item_count() - 1).unwrap();
        assert_eq!(list.viewport_bounds().bottom(), panel.bottom());
        assert_eq!(dock.bottom(), panel.bottom());
        assert!(list.is_following_tail());
        assert!((last.bottom() - panel.bottom()).abs() < px(1.));
        if height == 180. {
            assert!((last_top - last.top() - px(90.)).abs() < px(1.));
        } else if last_top != px(0.) {
            assert!((last.top() - last_top - px(90.)).abs() < px(1.));
        }
        last_top = last.top();
    }
    let dock = cx.debug_bounds("agent-dock").unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: dock.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(220.))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    draw(cx);
    let jump = cx
        .debug_bounds("agent-jump-latest")
        .expect("scroll through dock");
    assert!(jump.bottom() < dock.top());
    assert!(!list.is_following_tail());
    cx.simulate_click(jump.center(), Modifiers::none());
    draw(cx);
    assert!(list.is_following_tail());
    assert_eq!(
        list.bounds_for_item(list.item_count() - 1).unwrap().top(),
        last_top
    );

    // A blocking prompt gets its own space. Dismissing it restores the
    // overlay without retaining stale tail padding or losing follow mode.
    for banner in [true, false] {
        harness.update(cx, |h, cx| {
            h.banner = banner;
            cx.notify();
        });
        draw(cx);
        draw(cx);
        let dock = cx.debug_bounds("agent-dock").unwrap();
        let edge = if banner { dock.top() } else { dock.bottom() };
        assert_eq!(list.viewport_bounds().bottom(), edge);
        assert!(list.is_following_tail());
        let last = list.bounds_for_item(list.item_count() - 1).unwrap();
        assert!((last.bottom() - edge).abs() < px(1.));
        if !banner {
            assert_eq!(last.top(), last_top);
        }
    }
}

#[gpui::test]
fn rich_text_layout_cache_eliminates_repeat_shaping_during_scrolling(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    let mut transcript_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        transcript_slot = Some(transcript.clone());
        let harness = cx.new(|_| ShellTranscriptHarness {
            transcript,
            dock_counter: 0,
            dock_height: 40.,
            banner: false,
        });
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let transcript = transcript_slot.unwrap();
    cx.simulate_resize(size(px(820.), px(640.)));
    let actor = populate_long_session(40);
    present(&transcript, &actor, cx);
    draw(cx);
    let viewport = transcript.read_with(cx, |v, _| v.list.viewport_bounds());
    let center = viewport.center();

    // Warm initial viewport rows, then reset cache stats before 12 wheel ticks.
    for _ in 0..2 {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(point(px(0.), px(20.))),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
    }

    reset_text_layout_cache_stats();
    for _ in 0..12 {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(point(px(0.), px(12.))),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
    }
    let (hits, misses) = text_layout_cache_stats();
    assert!(
        hits > 0 && hits >= misses * 5,
        "expected RichText L3 TextLayout cache to serve >83% of scroll frames without reshaping \
         (got hits={hits}, misses={misses})"
    );

    // Total scroll up is 2*20 + 12*12 = 184px (> 96px threshold): sibling JumpLatestOverlay
    // must be visible and restore tail-following when clicked.
    let jump = cx
        .debug_bounds("agent-jump-latest")
        .expect("JumpLatestOverlay must appear after scrolling away >= 96px");
    cx.simulate_click(jump.center(), Modifiers::none());
    draw(cx);
    assert!(transcript.read_with(cx, |v, _| v.following()));
    assert!(cx.debug_bounds("agent-jump-latest").is_none());
}

#[gpui::test]
fn selection_remains_accurate_after_scrolling(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::input::bind_keys(cx);
        crate::features::chat_session::bind_keys(cx);
    });
    let mut transcript_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(TranscriptView::new);
        transcript_slot = Some(transcript.clone());
        let harness = cx.new(|_| ShellTranscriptHarness {
            transcript,
            dock_counter: 0,
            dock_height: 40.,
            banner: false,
        });
        gpui_kit::base::Root::new(harness, window, cx)
    });
    let transcript = transcript_slot.unwrap();
    cx.simulate_resize(size(px(820.), px(640.)));
    let actor = populate_long_session(30);
    present(&transcript, &actor, cx);
    draw(cx);
    let viewport = transcript.read_with(cx, |v, _| v.list.viewport_bounds());
    let center = viewport.center();

    for _ in 0..8 {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(point(px(0.), px(16.))),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
    }

    // Drag across the visible viewport after scrolling: selection must still
    // activate, capture real text, and copy cleanly.
    let drag_start = point(viewport.left() + px(40.), viewport.top() + px(60.));
    let drag_end = point(viewport.right() - px(40.), viewport.bottom() - px(60.));
    cx.simulate_mouse_down(drag_start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(drag_end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(drag_end, MouseButton::Left, Modifiers::none());
    draw(cx);

    let selected = transcript.read_with(cx, |v, cx| v.selection.selected_text(cx));
    assert!(
        !selected.trim().is_empty(),
        "dragging across transcript rows immediately after scrolling must select text"
    );
}
