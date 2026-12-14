//! A long Agent conversation in the transcript: what a frame costs while it
//! scrolls (real wheel events), while the window resizes, and while the last
//! answer streams in. Run with `--features perf-bench`; profile the test
//! binary, never the running app.
use super::*;
use crate::agent::contract::dto::AgentProjection;
use crate::bench::{self, Samples};
use core::prelude::v1::test;
use gpui::*;
use serde_json::json;
use std::time::Instant;

/// One answer as an Agent writes them: headings, prose with inline code and
/// links, a list, a code fence, a table, and a CJK paragraph.
fn answer(i: usize) -> String {
    format!(
        "## Step {i}: what changed\n\n\
         I read `src/app/mod.rs` and **found** the cause: the view re-renders on every \
         [frame](https://example.com/{i}) while `running` is true, so each tick lays out \
         the whole tree again.\n\n\
         - Move the timer into `ui::motion` so it shares one clock\n\
         - Keep `Workspace::open` off the foreground thread\n\
         - Re-run `cargo test -p po-app` and compare\n\n\
         ```rust\n\
         fn tick(&mut self, window: &mut Window, cx: &mut App) {{\n\
         \x20   let now = cx.background_executor().now();\n\
         \x20   for row in self.rows.iter_mut() {{\n\
         \x20       row.advance(now);\n\
         \x20   }}\n\
         \x20   window.request_animation_frame();\n\
         }}\n\
         ```\n\n\
         | Surface | Before | After |\n\
         |---|---|---|\n\
         | Sidebar | 120/s | 30/s |\n\
         | Header | 120/s | 30/s |\n\
         | Chat | 120/s | 10/s |\n\n\
         这一步把循环动画改成按需重画：只有画面真的会变时才重画，滚出视野就停。\
         同一个视图里的多个动画一起重画，不再各自计时。\n"
    )
}

fn projected(texts: &[String]) -> AgentProjection {
    use po_agent::agent::domain::agent_events::{EnvelopeInput, create_agent_event_envelope};
    use po_agent::agent::domain::transcript::display_projection::ProjectionOptions;
    use po_agent::agent::domain::transcript::transcript_reducer::{
        apply_agent_events, create_agent_projection,
    };
    let envelopes: Vec<_> = texts
        .iter()
        .enumerate()
        .flat_map(|(i, text)| {
            let turn = format!("turn-{i}");
            [
                (
                    "user.message",
                    json!({"text": format!("Question {i}: why is it slow?")}),
                    format!("user-{i}"),
                ),
                (
                    "assistant.completed",
                    json!({"text": text}),
                    format!("item-{i}"),
                ),
            ]
            .into_iter()
            .map(move |(kind, payload, item)| (kind, payload, item, turn.clone()))
        })
        .enumerate()
        .map(|(index, (kind, payload, item, turn))| {
            create_agent_event_envelope(EnvelopeInput {
                sequence: index as i64 + 1,
                session_id: "session".into(),
                runtime_id: "agent".into(),
                event_type: kind.into(),
                payload,
                item_id: Some(item),
                turn_id: Some(turn),
                ..Default::default()
            })
            .unwrap()
        })
        .collect();
    let display = apply_agent_events(
        &create_agent_projection(),
        &envelopes,
        ProjectionOptions::default(),
    );
    AgentProjection::project(&display, None).unwrap()
}

fn show(view: &Entity<TranscriptView>, projection: AgentProjection, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.set_input(
            TranscriptInput {
                projection,
                ..Default::default()
            },
            cx,
        )
    });
}

#[test]
fn chat_transcript_frame_cost() {
    let turns = bench::sections() * 5;
    let mut texts: Vec<String> = (0..turns).map(answer).collect();
    let lines = texts.iter().map(|t| t.lines().count()).sum::<usize>();
    let mut app = bench::app();
    app.executor().allow_parking();
    let (view, cx) = app.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.simulate_resize(size(px(900.), px(800.)));
    let t = Instant::now();
    show(&view, projected(&texts), cx);
    let first = t.elapsed().as_secs_f64() * 1000. + bench::draw(cx);
    bench::draw(cx);

    // Back up through the conversation with trackpad-like wheel events.
    let at = point(px(450.), px(400.));
    let mut scroll = Samples(Vec::new());
    for _ in 0..bench::frames() {
        let t = Instant::now();
        cx.simulate_event(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(48.))),
            ..Default::default()
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        scroll.0.push(t.elapsed().as_secs_f64() * 1000.);
    }

    let mut resize = Samples(Vec::new());
    for i in 0..60 {
        cx.simulate_resize(size(px(900. - 6. * (i + 1) as f32), px(800.)));
        resize.0.push(bench::draw(cx));
    }

    // The last answer grows a sentence at a time, as it streams.
    let mut stream = Samples(Vec::new());
    for i in 0..40 {
        texts
            .last_mut()
            .unwrap()
            .push_str(&format!(" Streamed sentence {i} adds a few words."));
        // Folding the events is the session's work, not the frame's.
        let projection = projected(&texts);
        let t = Instant::now();
        show(&view, projection, cx);
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        stream.0.push(t.elapsed().as_secs_f64() * 1000.);
    }

    bench::report("chat", lines, first, &scroll, &resize);
    po_platform::outputln!(
        "BENCH {}",
        json!({
            "surface": "chat-stream",
            "turns": turns,
            "streamMeanMs": stream.mean(),
            "streamP95Ms": stream.p95(),
        })
    );
}
