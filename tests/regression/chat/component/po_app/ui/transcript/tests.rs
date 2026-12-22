//! TS history-status acceptance through the real virtualized transcript.
#[path = "tests/continuity.rs"]
mod continuity;
#[path = "tests/scroll_compositing.rs"]
mod scroll_compositing;
#[path = "tests/selection.rs"]
mod selection;
#[path = "tests/streaming.rs"]
mod streaming;
#[path = "tests/tool_progress.rs"]
mod tool_progress;

use super::*;
use crate::agent::contract::{display_state::create_empty_agent_display, dto::AgentProjection};
use po_agent::agent::domain::agent_session_actor::{ActorOptions, SessionActor};
use core::prelude::v1::test;
use gpui::*;
use serde_json::json;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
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
    draw(cx);
}

#[gpui::test]
fn local_replay_gaps_do_not_render_a_native_history_warning(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let mut display = create_empty_agent_display();
    display.set("missingRanges", json!([{ "from": 1, "to": 42 }]));
    show(&view, AgentProjection::project(&display, None).unwrap(), cx);
    assert!(cx.debug_bounds("agent-history-notice").is_none());
}

#[gpui::test]
fn unknown_native_history_is_disclosed_even_without_message_rows_and_clears_on_recovery(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let actor = SessionActor::new(ActorOptions {
        sequence: 42,
        ..Default::default()
    })
    .unwrap();
    actor.dispatch(json!({ "type": "history.loaded", "coverage": "unknown", "reason": "replay-unverified" })).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    show(
        &view,
        AgentProjection::project(&actor.snapshot().display, None).unwrap(),
        cx,
    );
    assert!(
        cx.debug_bounds("agent-history-summary:Some history messages may not be shown.")
            .is_some()
    );
    assert!(!view.read_with(cx, |view, _| view.model.borrow().history_notice_open));
    let bounds = cx
        .debug_bounds("agent-history-notice")
        .expect("a recoverable native history gap must be visible");
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.model.borrow().history_notice_open));
    assert!(cx.debug_bounds("agent-history-reason:This Agent does not confirm whether it has returned every message.").is_some());
    actor
        .dispatch(json!({ "type": "history.loaded", "coverage": "complete" }))
        .unwrap();
    show(
        &view,
        AgentProjection::project(&actor.snapshot().display, None).unwrap(),
        cx,
    );
    assert!(cx.debug_bounds("agent-history-notice").is_none());
}

#[gpui::test]
fn partial_native_history_and_display_truncation_have_distinct_visible_explanations(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    for (coverage, truncated, summary) in [
        (
            "partial",
            false,
            "agent-history-summary:Only part of this conversation is shown.",
        ),
        (
            "complete",
            true,
            "agent-history-summary:Showing recent messages.",
        ),
    ] {
        let mut display = create_empty_agent_display();
        display.set(
            "history",
            json!({"coverage": coverage, "reason": "read-limit"}),
        );
        display.set("displayWindow", json!({"truncated": truncated}));
        show(&view, AgentProjection::project(&display, None).unwrap(), cx);
        assert!(
            cx.debug_bounds(summary).is_some(),
            "{coverage}, truncated={truncated}"
        );
    }
}

#[gpui::test]
fn changing_native_coverage_remeasures_the_existing_first_message_row(cx: &mut TestAppContext) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    actor.append_event(EventInput {
        session_id: "saved".into(), runtime_id: "codex".into(), provider_session_id: Some("native".into()),
        event: json!({"type": "assistant.completed", "turnId": "turn", "itemId": "answer", "payload": {"text": "Recovered answer"}}),
    }).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    actor
        .dispatch(json!({"type": "history.loaded", "coverage": "partial", "reason": "read-limit"}))
        .unwrap();
    show(
        &view,
        AgentProjection::project(&actor.snapshot().display, None).unwrap(),
        cx,
    );
    let original = view.read_with(cx, |view, _| view.model.borrow().row_signatures[0].clone());
    actor
        .dispatch(json!({"type": "history.loaded", "coverage": "unknown", "reason": "unverified"}))
        .unwrap();
    show(
        &view,
        AgentProjection::project(&actor.snapshot().display, None).unwrap(),
        cx,
    );
    let current = view.read_with(cx, |view, _| view.model.borrow().row_signatures[0].clone());
    assert_eq!(current.0, original.0, "the message identity remains stable");
    assert_ne!(
        current.1, original.1,
        "changed notice text must invalidate the virtual row's cached measurement"
    );
    assert!(
        cx.debug_bounds("agent-history-summary:Some history messages may not be shown.")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-history-summary:Only part of this conversation is shown.")
            .is_none()
    );
}

// `run-status.test.ts` and `reasoning.test.ts`: the live tail's one status.

fn projected(events: Vec<serde_json::Value>) -> AgentProjection {
    use po_agent::agent::domain::agent_events::{EnvelopeInput, create_agent_event_envelope};
    use po_agent::agent::domain::transcript::display_projection::ProjectionOptions;
    use po_agent::agent::domain::transcript::transcript_reducer::{
        apply_agent_events, create_agent_projection,
    };
    let envelopes: Vec<_> = events
        .into_iter()
        .enumerate()
        .map(|(index, event)| {
            create_agent_event_envelope(EnvelopeInput {
                sequence: index as i64 + 1,
                session_id: "session".into(),
                runtime_id: "agent".into(),
                event_type: event["type"].as_str().unwrap().into(),
                payload: event["payload"].clone(),
                item_id: event["itemId"].as_str().map(str::to_owned),
                turn_id: event["turnId"].as_str().map(str::to_owned),
                emitted_at: event["at"].as_i64().map(|ms| {
                    chrono::DateTime::from_timestamp_millis(ms)
                        .unwrap()
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                }),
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

fn tail(projection: AgentProjection, working: bool) -> super::live_tail::LiveTail {
    super::live_tail::live_tail(&TranscriptInput {
        projection,
        working,
        runtime_label: "Codex".into(),
        ..Default::default()
    })
}

fn label(tail: &super::live_tail::LiveTail) -> Option<String> {
    tail.working
        .as_ref()
        .map(|(label, _)| label.replace(['\u{2068}', '\u{2069}'], ""))
}

/// `distinguishes native session preparation from genuine Thinking and then
/// yields to streaming text`.
#[test]
fn the_live_tail_says_preparing_then_thinking_and_yields_to_streaming_text() {
    use super::live_tail::{RunStatus, agent_run_status_code, agent_submission_status_label};
    use crate::agent::contract::session_port::AgentSubmissionStage;
    crate::localization::set_current("en");
    let idle = projected(vec![]);
    assert_eq!(agent_run_status_code(&idle, true), None);
    let preparing =
        agent_submission_status_label(Some(AgentSubmissionStage::PreparingSession), "Codex")
            .unwrap()
            .replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(preparing, "Preparing Codex");
    assert_eq!(
        agent_submission_status_label(Some(AgentSubmissionStage::StartingTurn), "Codex").as_deref(),
        Some("Starting turn")
    );
    let running = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-live", "payload": {"prompt": "Hi"}}),
    ]);
    assert_eq!(
        agent_run_status_code(&running, true),
        Some(RunStatus::Thinking)
    );
    assert_eq!(agent_run_status_code(&running, false), None);
    let streaming = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-live", "payload": {"prompt": "Hi"}}),
        json!({"type": "assistant.delta", "turnId": "turn-live", "itemId": "message-live", "payload": {"delta": "Streaming now"}}),
    ]);
    assert_eq!(agent_run_status_code(&streaming, true), None);
    assert_eq!(label(&tail(streaming, true)), None);
}

/// `uses one quiet live-tail indicator and reveals elapsed work after five
/// seconds`, `excludes approval wait from the active run duration`.
#[test]
fn elapsed_work_shows_after_five_seconds_without_approval_waits() {
    use super::live_tail::agent_run_active_elapsed_ms;
    crate::localization::set_current("en");
    let now = crate::clock::now_ms();
    let started = |at: i64| {
        projected(vec![
            json!({"type": "turn.started", "turnId": "turn-live", "at": at, "payload": {"prompt": "Hi"}}),
        ])
    };
    assert_eq!(
        label(&tail(started(now), true)).as_deref(),
        Some("Thinking")
    );
    let long = label(&tail(started(now - 6_500), true)).unwrap();
    assert!(
        long.starts_with("Thinking · ") && long.ends_with('s'),
        "{long}"
    );
    let waited = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-wait", "at": 1_000, "payload": {"prompt": "Inspect"}}),
        json!({"type": "approval.requested", "turnId": "turn-wait", "itemId": "approval-wait", "at": 4_000, "payload": {"requestId": "approval-wait", "kind": "command", "title": "Run"}}),
        json!({"type": "approval.resolved", "turnId": "turn-wait", "itemId": "approval-wait", "at": 9_000, "payload": {"requestId": "approval-wait", "decision": "accept"}}),
    ]);
    let turn = waited.turns[0].clone();
    assert_eq!(turn.user_wait_started_at_ms, None);
    assert_eq!(turn.user_wait_duration_ms, Some(5_000.));
    assert_eq!(
        agent_run_active_elapsed_ms(Some(&turn), 12_000),
        Some(6_000)
    );
}

/// `keeps an official non-transcript working pulse visible around native
/// tool activity`, `renders only the current connection state`, `keeps a
/// streaming reasoning summary behind the single live-tail status`.
#[test]
fn tools_keep_the_working_pulse_reasoning_stays_behind_it_and_a_connection_state_replaces_it() {
    use super::live_tail::{RunStatus, agent_run_status_code};
    crate::localization::set_current("en");
    let tool = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-working", "payload": {"prompt": "List files"}}),
        json!({"type": "tool.started", "turnId": "turn-working", "itemId": "tool-list", "payload": {"kind": "command", "tool": "list", "label": "List", "status": "running"}}),
    ]);
    assert_eq!(agent_run_status_code(&tool, true), Some(RunStatus::Working));
    assert_eq!(label(&tail(tool, true)).as_deref(), Some("Working"));
    let reasoning = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-reasoning", "payload": {"prompt": "Inspect"}}),
        json!({"type": "reasoning.summary.delta", "turnId": "turn-reasoning", "itemId": "reasoning-summary", "payload": {"delta": "Inspecting the project structure."}}),
    ]);
    let live = tail(reasoning, true);
    let (status, summary) = live.working.clone().unwrap();
    assert_eq!(status, "Thinking");
    assert_eq!(
        summary.map(|(_, text)| text).as_deref(),
        Some("Inspecting the project structure.")
    );
    let mut reconnecting = projected(vec![
        json!({"type": "turn.started", "turnId": "turn-live", "payload": {"prompt": "Hi"}}),
    ]);
    reconnecting.connection_status = serde_json::from_value(json!({
        "state": "reconnecting", "message": "Reconnecting… 4/5", "attempt": 4, "maxAttempts": 5,
        "turnId": "turn-live", "sequence": 4
    }))
    .ok();
    let live = tail(reconnecting, true);
    assert_eq!(
        live.connection.as_ref().map(|c| c.message.as_str()),
        Some("Reconnecting… 4/5")
    );
    assert!(
        live.working.is_none(),
        "the connection state replaces the pulse"
    );
    assert!(tail(projected(vec![]), false).connection.is_none());
}

// `messages.test.ts` and `run-status.test.ts`: what the transcript draws.

fn admitted(actor: &SessionActor, status: &str) {
    actor
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "one", "operationId": "operation", "kind": "start", "status": status,
            "userMessageId": "client", "intentFingerprint": "fingerprint",
            "intent": {"prompt": "Hello once", "promptMentions": [], "referenceDisplays": [], "model": null, "effort": null, "mode": null}}}))
        .unwrap();
}

fn user_part_ids(actor: &SessionActor) -> Vec<String> {
    actor
        .snapshot()
        .display
        .parts
        .iter()
        .filter(|p| p["kind"] == "user")
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect()
}

fn present(view: &Entity<TranscriptView>, actor: &SessionActor, cx: &mut VisualTestContext) {
    show(
        view,
        AgentProjection::project(&actor.snapshot().display, None).unwrap(),
        cx,
    );
}

/// `keeps queued / outcome-unknown / rejected / cancelled delivery
/// information readable`; `renders the same Main user part through
/// admission, echo and completion without a duplicate bubble`.
#[gpui::test]
fn a_prompt_shows_once_with_its_delivery_state_until_the_native_turn_takes_it(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let selector = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    for (status, then, label) in [
        ("queued", None, "agent.status.queued"),
        (
            "dispatching",
            Some("command.outcome-unknown"),
            "agent.status.deliveryUnknown",
        ),
        (
            "dispatching",
            Some("command.rejected"),
            "agent.status.notSent",
        ),
        (
            "dispatching",
            Some("command.cancelled"),
            "agent.status.notSent",
        ),
    ] {
        let actor = SessionActor::new(ActorOptions::default()).unwrap();
        admitted(&actor, status);
        if let Some(event) = then {
            actor
                .dispatch(json!({"type": event, "commandId": "one"}))
                .unwrap();
        }
        present(&view, &actor, cx);
        let ids = user_part_ids(&actor);
        assert_eq!(ids.len(), 1, "{status} {then:?}");
        assert!(
            cx.debug_bounds(selector(format!("agent-user-message:{}", ids[0])))
                .is_some()
        );
        let label = crate::localization::t(label);
        assert!(
            cx.debug_bounds(selector(format!("agent-delivery:{label}")))
                .is_some(),
            "{status} {then:?}: {label}"
        );
    }
    // Admission, the native echo and completion: one prompt, no state line.
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    admitted(&actor, "dispatching");
    present(&view, &actor, cx);
    let id = user_part_ids(&actor)[0].clone();
    for event in [
        json!({"type": "turn.started", "turnId": "turn", "payload": {"userMessageId": "client", "submissionId": "one"}}),
        json!({"type": "user.message", "turnId": "turn", "itemId": "native", "payload": {"clientUserMessageId": "client", "text": "Native compiled input"}}),
        json!({"type": "turn.completed", "turnId": "turn", "payload": {}}),
    ] {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
        present(&view, &actor, cx);
        assert_eq!(
            user_part_ids(&actor),
            std::slice::from_ref(&id),
            "no second bubble"
        );
        assert!(
            cx.debug_bounds(selector(format!("agent-user-message:{id}")))
                .is_some()
        );
        for label in [
            "agent.status.queued",
            "agent.status.deliveryUnknown",
            "agent.status.notSent",
        ] {
            let label = crate::localization::t(label);
            assert!(
                cx.debug_bounds(selector(format!("agent-delivery:{label}")))
                    .is_none()
            );
        }
    }
}

/// `discloses partial reply content without pretending the native turn
/// failed`; `renders one muted duration summary after a terminal Agent
/// turn`.
#[gpui::test]
fn a_partial_reply_is_disclosed_and_a_finished_turn_says_how_long_it_worked(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    let event = |event: serde_json::Value| {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    };
    event(
        json!({"type": "assistant.completed", "turnId": "turn", "itemId": "answer", "payload": {"text": "Visible prefix", "truncated": true}}),
    );
    present(&view, &actor, cx);
    assert!(cx.debug_bounds("agent-reply-partial").is_some());
    let failed = crate::localization::t("agent.turn.status.failed");
    let failed: &'static str = Box::leak(format!("agent-reply-state:{failed}").into_boxed_str());
    assert!(cx.debug_bounds(failed).is_none());
    event(json!({"type": "turn.started", "turnId": "timed", "payload": {"restored": true}}));
    event(
        json!({"type": "turn.completed", "turnId": "timed", "payload": {"restored": true, "durationMs": 62_000}}),
    );
    present(&view, &actor, cx);
    assert!(
        cx.debug_bounds("agent-turn-summary:Worked for 1m 2s")
            .is_some()
    );
}

/// `renders a quiet document flow without role labels or a generic response
/// toolbar`: a prompt's media sit above its text, a workspace file reference
/// stays inline as its mention, and the answer follows in the document.
#[gpui::test]
fn a_prompt_shows_its_media_above_and_its_mentions_inline(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    actor
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "one", "operationId": "operation", "kind": "start", "status": "dispatching",
            "userMessageId": "client", "intentFingerprint": "fingerprint",
            "intent": {"prompt": "Review @docs/README.md architecture",
                "promptMentions": [{"referenceId": "file-1", "start": 7, "end": 22}],
                "referenceDisplays": [
                    {"id": "image-1", "kind": "attachment", "displayName": "capture.png", "mime": "image/png", "size": 128},
                    {"id": "file-1", "kind": "workspace-file", "displayName": "README.md", "relativePath": "docs/README.md"}
                ],
                "model": null, "effort": null, "mode": null}}}))
        .unwrap();
    present(&view, &actor, cx);
    let media = cx
        .debug_bounds("agent-media:capture.png")
        .expect("the image above");
    assert!(
        cx.debug_bounds("agent-media:README.md").is_none(),
        "a file is no media"
    );
    let mention = cx
        .debug_bounds("agent-mention:@docs/README.md")
        .expect("the file inline");
    assert!(media.origin.y < mention.origin.y, "media above the prompt");
}

fn append_scroll_test_answer(actor: &SessionActor, index: usize) {
    actor
        .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
            session_id: "session".into(),
            runtime_id: "agent".into(),
            provider_session_id: None,
            event: json!({"type": "assistant.completed", "turnId": format!("turn-{index}"), "itemId": format!("answer-{index}"),
                "payload": {"text": format!("Answer {index}\n\nwith a second paragraph")}}),
        })
        .unwrap();
}

#[gpui::test]
fn reduced_motion_places_a_submission_at_its_final_position_immediately(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for index in 0..40 {
        append_scroll_test_answer(&actor, index);
    }
    present(&view, &actor, cx);
    draw(cx);
    view.update(cx, |v, _| {
        v.model.borrow_mut().reduce_motion = true;
        v.follow_submission();
    });
    append_scroll_test_answer(&actor, 40);
    present(&view, &actor, cx);
    draw(cx);
    let last = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            let bounds = v.list.bounds_for_item(v.list.item_count() - 1).unwrap();
            (bounds.bottom(), v.list.viewport_bounds().bottom())
        })
    };
    let (bottom, edge) = last(cx);
    assert_eq!(bottom, edge);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    draw(cx);
    assert_eq!(last(cx), (bottom, edge));
}

/// `Transcript scrolling intent`: a scroll toward the start releases
/// following (past the list's 1px bottom tolerance: 2, 10 or 79 px), so new
/// rows no longer pull the view down; it follows again only at the bottom
/// or on Jump to latest.
#[gpui::test]
fn a_small_upward_scroll_releases_following_until_the_bottom_or_jump_to_latest(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    for up in [2., 10., 79.] {
        let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
        let actor = SessionActor::new(ActorOptions::default()).unwrap();
        for index in 0..40 {
            append_scroll_test_answer(&actor, index);
        }
        present(&view, &actor, cx);
        draw(cx);
        let following = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.following());
        assert!(following(cx), "{up}: a new transcript follows");
        let middle = view.read_with(cx, |v, _| v.list.viewport_bounds()).center();
        cx.simulate_event(ScrollWheelEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(up))),
            ..Default::default()
        });
        draw(cx);
        assert!(!following(cx), "{up}: scrolling up releases following");
        let top = |cx: &mut VisualTestContext| {
            let top = view.read_with(cx, |v, _| v.list.logical_scroll_top());
            (top.item_ix, top.offset_in_item)
        };
        let before = top(cx);
        append_scroll_test_answer(&actor, 40);
        present(&view, &actor, cx);
        draw(cx);
        assert!(!following(cx));
        assert_eq!(top(cx), before, "{up}: the view stays");
        let jump = cx
            .debug_bounds("agent-jump-latest")
            .expect("Jump to latest");
        cx.simulate_click(jump.center(), Modifiers::none());
        draw(cx);
        assert!(following(cx), "{up}: Jump to latest follows again");
        assert!(cx.debug_bounds("agent-jump-latest").is_none());
        // Up, then back down to the bottom: following resumes.
        cx.simulate_event(ScrollWheelEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(up))),
            ..Default::default()
        });
        draw(cx);
        assert!(!following(cx));
        cx.simulate_event(ScrollWheelEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(-(up + 200.)))),
            ..Default::default()
        });
        draw(cx);
        draw(cx);
        assert!(following(cx), "{up}: the bottom follows again");
    }
}

/// `desktop-agent.tool-group`: `renders one line per step`; `shows a long
/// exploration run as one Explored line that opens into its steps`. Since
/// 07d023a20 (animated disclosures) each step opens and closes on its own
/// instead of the TS rule of one inline detail at a time.
#[gpui::test]
fn a_tool_group_opens_its_steps_and_unfolds_its_exploration(cx: &mut TestAppContext) {
    check_tool_disclosures(cx, None);
}

#[gpui::test]
fn afterglow_reordered_steps_keep_independent_details(cx: &mut TestAppContext) {
    check_tool_disclosures(cx, Some(crate::features::ui_templates::afterglow_skin));
}

#[gpui::test]
fn template_show_steps_keeps_independent_tool_details(cx: &mut TestAppContext) {
    check_tool_disclosures(cx, Some(crate::features::ui_templates::soda_skin));
}

fn check_tool_disclosures(
    cx: &mut TestAppContext,
    skin: Option<fn() -> std::sync::Arc<crate::features::ui_templates::Skin>>,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    let mut visible_steps = false;
    if let Some(make) = skin {
        let skin = make();
        visible_steps = skin
            .layout(po_ui_templates::surface::Region::Activity)
            .metrics
            .show_steps;
        view.update(cx, |v, cx| v.set_skin(skin, cx));
    }
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    let event = |event: serde_json::Value| {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    };
    event(json!({"type": "turn.started", "turnId": "turn", "payload": {"prompt": "Look"}}));
    let tool = |item: &str, tool: &str, path: &str, output: &str| {
        event(
            json!({"type": "tool.started", "turnId": "turn", "itemId": item,
            "payload": {"kind": "tool", "tool": tool, "label": tool, "status": "running",
                "input": {"path": path}}}),
        );
        event(
            json!({"type": "command.output.delta", "turnId": "turn", "itemId": item,
            "payload": {"delta": output}}),
        );
        event(
            json!({"type": "tool.completed", "turnId": "turn", "itemId": item,
            "payload": {"kind": "tool", "tool": tool, "label": tool, "status": "completed",
                "input": {"path": path}}}),
        );
    };
    tool("bash", "bash", "", "passed");
    tool("read", "read", "package.json", "contents");
    present(&view, &actor, cx);
    let ids: Vec<String> = actor
        .snapshot()
        .display
        .parts
        .iter()
        .filter(|p| p["kind"] != "user")
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 2, "two steps");
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    // Settled, the two steps fold in place into one sentence that opens onto
    // them.
    let row = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        m.rows
            .iter()
            .find(|r| r.tool_group)
            .map(|r| r.row.id.clone())
            .expect("a tool group")
    });
    if visible_steps {
        assert!(
            cx.debug_bounds(leak(format!("agent-work-fold:{row}")))
                .is_none()
        );
    } else {
        let work = cx
            .debug_bounds(leak(format!("agent-work-fold:{row}")))
            .expect("one sentence for the settled run");
        assert!(
            cx.debug_bounds(leak(format!("agent-step:{}", ids[0])))
                .is_none(),
            "folded, the steps are not drawn"
        );
        cx.simulate_click(work.center(), Modifiers::none());
        draw(cx);
    }
    let open = |cx: &mut VisualTestContext, id: &str| {
        let line = cx.debug_bounds(leak(format!("agent-step:{id}"))).unwrap();
        cx.simulate_click(line.center(), Modifiers::none());
        draw(cx);
    };
    let shown = |cx: &mut VisualTestContext, id: &str| {
        cx.debug_bounds(leak(format!("agent-step-detail:{id}")))
            .is_some()
    };
    open(cx, &ids[0]);
    assert!(shown(cx, &ids[0]) && !shown(cx, &ids[1]));
    open(cx, &ids[1]);
    assert!(
        shown(cx, &ids[0]) && shown(cx, &ids[1]),
        "each step opens on its own"
    );
    open(cx, &ids[1]);
    assert!(shown(cx, &ids[0]) && !shown(cx, &ids[1]));
    open(cx, &ids[0]);
    assert!(!shown(cx, &ids[0]));
    // Four more settled reads: the run folds into one Explored line.
    for index in 0..4 {
        tool(
            &format!("more-{index}"),
            "read",
            &format!("src/{index}.ts"),
            "text",
        );
    }
    present(&view, &actor, cx);
    let projection = AgentProjection::project(&actor.snapshot().display, None).unwrap();
    let tools: Vec<_> = projection
        .parts
        .iter()
        .filter(|p| p.kind != "user")
        .cloned()
        .collect();
    let segments = super::super::activity::agent_tool_steps::agent_tool_step_segments(&tools);
    let super::super::activity::agent_tool_steps::AgentToolStepSegment::Group {
        id,
        kind: super::super::activity::folding_policy::StepGroupKind::Explored { .. },
        parts,
    } = &segments[segments.len() - 1]
    else {
        panic!("an Explored line: {segments:?}")
    };
    if visible_steps {
        for step in parts {
            assert!(
                cx.debug_bounds(leak(format!("agent-step:{}", step.id)))
                    .is_some()
            );
        }
        return;
    }
    let fold = cx
        .debug_bounds(leak(format!("agent-fold:{id}")))
        .expect("one Explored line");
    let folded: Vec<String> = parts.iter().map(|p| p.id.clone()).collect();
    assert!(
        cx.debug_bounds(leak(format!("agent-step:{}", folded[0])))
            .is_none()
    );
    cx.simulate_click(fold.center(), Modifiers::none());
    draw(cx);
    for id in &folded {
        assert!(
            cx.debug_bounds(leak(format!("agent-step:{id}"))).is_some(),
            "{id}"
        );
    }
}

// `desktop-agent.virtual-timeline.test.ts`: the transcript's own bounds.

fn answers(texts: impl IntoIterator<Item = String>) -> AgentProjection {
    projected(
        texts
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                json!({"type": "assistant.completed", "turnId": format!("turn-{}", i / 4),
                    "itemId": format!("item-{i}"), "payload": {"text": text}})
            })
            .collect(),
    )
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// `keeps a 2,000-row fixture below the 120 mounted-row budget`: only the
/// rows in view are drawn, and a followed transcript shows its end.
#[gpui::test]
fn a_long_conversation_draws_only_the_rows_in_view(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    show(&view, answers((0..2_000).map(|i| format!("Row {i}"))), cx);
    draw(cx);
    let ids: Vec<String> = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .map(|r| r.row.id.clone())
            .collect()
    });
    assert_eq!(ids.len(), 2_000);
    let drawn: Vec<&String> = ids
        .iter()
        .filter(|id| cx.debug_bounds(leak(format!("agent-row:{id}"))).is_some())
        .collect();
    assert!(!drawn.is_empty() && drawn.len() <= 120, "{}", drawn.len());
    assert!(drawn.contains(&ids.last().unwrap()), "followed to the end");
}

/// Meaningful fence languages surface a quiet corner label while generic
/// `text` fences omit the noise; copying works on both.
#[gpui::test]
fn a_fence_names_its_language_and_copies_its_source(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    show(&view, answers(["```rust\nfn hi() {}\n```".to_owned()]), cx);
    draw(cx);
    assert!(cx.debug_bounds("agent-code-language:rust").is_some());
    let copy = cx.debug_bounds("agent-code-copy").unwrap();
    cx.simulate_click(copy.center(), Modifiers::default());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("fn hi() {}")
    );

    // Plain `text` fences hide the meaningless language tag while keeping copy.
    show(&view, answers(["```text\n项目备注\n```".to_owned()]), cx);
    draw(cx);
    assert!(cx.debug_bounds("agent-code-language:text").is_none());
    let copy = cx.debug_bounds("agent-code-copy").unwrap();
    cx.simulate_click(copy.center(), Modifiers::default());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("项目备注")
    );
}

/// A Chat code block's top-right corner always reads the same way, in one
/// flat quiet style: its language, then a copy icon (no pill appearing on
/// hover). Clicking the icon with a realistic two-phase press never starts
/// text selection, shows a transient `Copied` check even after leaving the
/// block, and resets after 1.6s with zero layout shift.
#[gpui::test]
fn chat_code_block_corner_reads_language_then_copy_and_click_shows_copied_feedback(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    let source = "fn greet(name: &str) -> String {\n    format!(\"hello {name}\")\n}";
    show(&view, answers([format!("```rust\n{source}\n```")]), cx);
    draw(cx);

    let copy_snapshot = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            gpui_kit::base::test_support::snapshots(window)
                .into_iter()
                .find(|s| {
                    s.path()
                        .last()
                        .is_some_and(|id| format!("{id:?}").contains(":copy"))
                })
                .expect("code block copy button snapshot")
        })
    };

    let code_bounds = cx
        .debug_bounds("agent-code-scroll")
        .expect("code block scroll bounds");
    let copy_bounds = cx
        .debug_bounds("agent-code-copy")
        .expect("code block copy button bounds");
    let language = cx
        .debug_bounds("agent-code-language:rust")
        .expect("code block language tag");
    assert!(cx.debug_bounds("agent-code-copied").is_none());

    // 1. At rest, with the pointer outside the block, the corner already
    //    reads language then copy: both visible, side by side, centred.
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    draw(cx);
    let resting = copy_snapshot(cx);
    assert!(
        resting.visible(),
        "the copy icon rests visible beside the language"
    );
    assert_eq!(resting.label(), Some("Copy"));
    assert!(
        copy_bounds.left() >= language.right()
            && (copy_bounds.center().y - language.center().y).abs() < px(1.5),
        "copy sits right after the language on one line: {language:?} {copy_bounds:?}"
    );
    assert!(
        copy_bounds.right() <= code_bounds.right() && copy_bounds.top() >= code_bounds.top(),
        "the corner stays inside the block: {copy_bounds:?} in {code_bounds:?}"
    );

    // 2. Realistic two-phase human click (MouseDown -> frame -> tiny tremor -> MouseUp):
    //    copies exact source, never begins DocumentSelection, and enters Copied state.
    cx.simulate_mouse_down(copy_bounds.center(), MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(
        point(copy_bounds.center().x + px(1.), copy_bounds.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(copy_bounds.center().x + px(1.), copy_bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    draw(cx);

    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(source),
        "clicking copy must write the exact code block source to clipboard"
    );
    assert!(
        !view.read_with(cx, |v, cx| v.selection.has_selection(cx)),
        "clicking copy must stop MouseDown propagation and never start text selection"
    );
    assert!(
        cx.debug_bounds("agent-code-copied").is_some(),
        "clicking copy must immediately render the Copied check"
    );
    assert_eq!(copy_snapshot(cx).label(), Some("Copied"));

    // 3. Moving the pointer out of the block keeps `Copied` during the 1.6s hold.
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    draw(cx);
    assert!(
        copy_snapshot(cx).visible() && cx.debug_bounds("agent-code-copied").is_some(),
        "Copied feedback must remain visible even after pointer leaves the code block"
    );

    // Zero layout shift across states.
    assert_eq!(
        cx.debug_bounds("agent-code-scroll").unwrap().size,
        code_bounds.size,
        "copying must not shift code block dimensions"
    );

    // 4. After 1.6s, Copied resets to the resting copy icon.
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(1_650));
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-code-copied").is_none(),
        "Copied confirmation must auto-reset after 1.6s"
    );
    let reset = copy_snapshot(cx);
    assert!(
        reset.visible() && reset.label() == Some("Copy"),
        "the copy icon rests visible again"
    );
}

/// `progressively discloses long Markdown without mounting an unbounded
/// initial document`.
#[gpui::test]
fn a_long_answer_shows_its_first_window_until_opened_in_full(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let blocks = crate::features::chat_session::domain::markdown_policy::INITIAL_BLOCK_LIMIT;
    show(&view, answers(["Paragraph\n\n".repeat(blocks + 20)]), cx);
    draw(cx);
    let show_full = leak(format!(
        "agent-md-disclosure:{}",
        crate::localization::t("agent.markdown.showFull")
    ));
    let collapse = leak(format!(
        "agent-md-disclosure:{}",
        crate::localization::t("agent.markdown.collapse")
    ));
    let disclosure = cx.debug_bounds(show_full).expect("a first window");
    let row = view.read_with(cx, |v, _| v.model.borrow().rows[0].row.id.clone());
    let row = leak(format!("agent-row:{row}"));
    let first = cx.debug_bounds(row).unwrap().size.height;
    cx.simulate_click(disclosure.center(), Modifiers::default());
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds(collapse).is_some());
    let opened = cx.debug_bounds(row).map(|b| b.size.height);
    assert!(
        opened.is_none_or(|h| h > first),
        "the full answer is longer"
    );
}

/// `animates only newly committed parts and does not replay entrance motion
/// after rerender`: what the conversation first shows does not enter; a
/// later answer fades in once, and neither its end nor a rerender of the
/// same conversation replays it. With reduced motion nothing enters.
#[gpui::test]
fn only_new_answers_fade_in_and_only_once(cx: &mut TestAppContext) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    let entering = |view: &Entity<TranscriptView>, cx: &mut VisualTestContext| {
        let rows: Vec<String> = view.read_with(cx, |v, _| {
            v.model
                .borrow()
                .rows
                .iter()
                .map(|row| row.row.id.clone())
                .collect()
        });
        rows.into_iter()
            .filter(|id| {
                let selector: &'static str =
                    Box::leak(format!("agent-row-entering:{id}").into_boxed_str());
                cx.debug_bounds(selector).is_some()
            })
            .collect::<Vec<_>>()
    };
    for reduce_motion in [false, true] {
        let actor = SessionActor::new(ActorOptions::default()).unwrap();
        let answer = |n: usize| {
            actor.append_event(EventInput {
                session_id: "s".into(), runtime_id: "codex".into(), provider_session_id: Some("native".into()),
                event: json!({"type": "assistant.completed", "turnId": "turn", "itemId": format!("answer-{n}"), "payload": {"text": format!("Message {n}")}}),
            }).unwrap();
            AgentProjection::project(&actor.snapshot().display, None).unwrap()
        };
        let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
        view.update(cx, |v, _| {
            v.model.borrow_mut().reduce_motion = reduce_motion
        });
        show(&view, answer(0), cx);
        assert!(
            entering(&view, cx).is_empty(),
            "the first conversation is not new"
        );
        let next = answer(1);
        show(&view, next.clone(), cx);
        let new = entering(&view, cx);
        if reduce_motion {
            assert!(new.is_empty(), "{new:?}");
            continue;
        }
        assert_eq!(new.len(), 1, "{new:?}");
        let rows = view.read_with(cx, |v, _| v.model.borrow().rows.len());
        assert_eq!(
            new[0],
            view.read_with(cx, |v, _| v.model.borrow().rows[rows - 1].row.id.clone())
        );
        view.update(cx, |v, _| {
            for timeline in v.model.borrow_mut().entering.values_mut() {
                timeline.advance(std::time::Duration::from_millis(140));
            }
        });
        draw(cx);
        assert!(entering(&view, cx).is_empty(), "the motion ended");
        show(&view, next, cx);
        assert!(
            entering(&view, cx).is_empty(),
            "a rerender does not replay it"
        );
        assert!(view.read_with(cx, |v, _| v.model.borrow().entering.is_empty()));
    }
}

/// Opening a saved chat starts with an empty `startup_loading` frame before its
/// persisted turns arrive. That empty frame must not prematurely mark the
/// transcript as seeded, otherwise every loaded tool step and assistant answer
/// flashes in from opacity 0.
#[gpui::test]
fn loading_frame_then_saved_transcript_never_flashes_tools_or_answers(cx: &mut TestAppContext) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    let entering = |view: &Entity<TranscriptView>, cx: &mut VisualTestContext| {
        let rows: Vec<String> = view.read_with(cx, |v, _| {
            v.model
                .borrow()
                .rows
                .iter()
                .map(|row| row.row.id.clone())
                .collect()
        });
        rows.into_iter()
            .filter(|id| {
                let selector: &'static str =
                    Box::leak(format!("agent-row-entering:{id}").into_boxed_str());
                cx.debug_bounds(selector).is_some()
            })
            .collect::<Vec<_>>()
    };

    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = false);
    // Frame 0: empty startup_loading state (exact sequence when opening a saved chat).
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                startup_loading: true,
                ..TranscriptInput::default()
            },
            cx,
        );
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-startup-loading").is_some());

    // Frame 1: saved conversation hydrates with user, tool step, and assistant answer.
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for ev in [
        json!({"type": "turn.started", "turnId": "t1", "payload": {"prompt": "Check status"}}),
        json!({"type": "tool.completed", "turnId": "t1", "itemId": "tool-1", "payload": {"kind": "command", "label": "git status", "detail": {"command": "git status"}, "output": "clean"}}),
        json!({"type": "assistant.completed", "turnId": "t1", "itemId": "ans-1", "payload": {"text": "Repository is clean."}}),
    ] {
        actor
            .append_event(EventInput {
                session_id: "s".into(),
                runtime_id: "codex".into(),
                provider_session_id: Some("native".into()),
                event: ev,
            })
            .unwrap();
    }
    let loaded = AgentProjection::project(&actor.snapshot().display, None).unwrap();
    show(&view, loaded, cx);
    assert!(
        entering(&view, cx).is_empty(),
        "hydrated tools and answers must appear immediately at full opacity without flashing"
    );

    // Frame 2: a genuinely new live reply afterwards still gets its entrance motion.
    actor
        .append_event(EventInput {
            session_id: "s".into(),
            runtime_id: "codex".into(),
            provider_session_id: Some("native".into()),
            event: json!({"type": "assistant.completed", "turnId": "t2", "itemId": "ans-2", "payload": {"text": "Follow-up reply."}}),
        })
        .unwrap();
    let updated = AgentProjection::project(&actor.snapshot().display, None).unwrap();
    show(&view, updated, cx);
    assert_eq!(entering(&view, cx).len(), 1);
}

#[gpui::test]
fn long_user_message_wraps_within_narrow_sidebar_width(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.simulate_resize(size(px(340.), px(600.)));

    // 1. Plain long path + Chinese prompt (no mentions): must wrap inside 340px
    // rather than overflowing on a single unwrapped flex line.
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    actor
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "wrap-1", "operationId": "op-1", "kind": "start", "status": "dispatching",
            "userMessageId": "client-1", "intentFingerprint": "fp-1",
            "intent": {
                "prompt": "`/Users/supersayajin/Documents/puppyone Vault/游戏/历史最佳游戏.md` 把《艾迪芬奇的记忆》改为已玩完",
                "promptMentions": [],
                "referenceDisplays": [],
                "model": null, "effort": null, "mode": null
            }}}))
        .unwrap();
    present(&view, &actor, cx);
    draw(cx);
    let id = user_part_ids(&actor)[0].clone();
    let sel: &'static str = Box::leak(format!("agent-user-message:{id}").into_boxed_str());
    let bubble = cx.debug_bounds(sel).expect("plain user message bubble");
    assert!(
        bubble.right() <= px(340.),
        "plain user message must stay within 340px sidebar: {bubble:?}"
    );
    assert!(
        bubble.size.height > px(56.),
        "long user message must wrap across multiple lines: {bubble:?}"
    );

    // 2. Long message mixed with an inline @mention must also wrap cleanly.
    let actor2 = SessionActor::new(ActorOptions::default()).unwrap();
    let prompt = "Please check @docs/README.md and `/Users/supersayajin/Documents/puppyone Vault/游戏/历史最佳游戏.md` for formatting";
    let start = prompt.find("@docs/README.md").unwrap();
    let end = start + "@docs/README.md".len();
    actor2
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "wrap-2", "operationId": "op-2", "kind": "start", "status": "dispatching",
            "userMessageId": "client-2", "intentFingerprint": "fp-2",
            "intent": {
                "prompt": prompt,
                "promptMentions": [{"referenceId": "file-1", "start": start, "end": end}],
                "referenceDisplays": [
                    {"id": "file-1", "kind": "workspace-file", "displayName": "README.md", "relativePath": "docs/README.md"}
                ],
                "model": null, "effort": null, "mode": null
            }}}))
        .unwrap();
    present(&view, &actor2, cx);
    draw(cx);
    let id2 = user_part_ids(&actor2)[0].clone();
    let sel2: &'static str = Box::leak(format!("agent-user-message:{id2}").into_boxed_str());
    let bubble2 = cx.debug_bounds(sel2).expect("mention user message bubble");
    assert!(
        bubble2.right() <= px(340.),
        "mention user message must stay within 340px sidebar: {bubble2:?}"
    );
    assert!(
        bubble2.size.height > px(56.),
        "mention user message must wrap across multiple lines: {bubble2:?}"
    );
}

#[gpui::test]
fn wide_canvas_constrains_column_right_aligns_user_messages_and_scales_turn_summary(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let viewport_width = 1100.;
    cx.simulate_resize(size(px(viewport_width), px(720.)));
    let col_max = super::super::CHAT_COLUMN_MAX;
    let col_left = (viewport_width - col_max) / 2.;
    let col_right = col_left + col_max;

    // 1. Short plain prompt: hugs content on the right edge of the 680px column.
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    actor
        .dispatch(json!({"type": "command.received", "command": {
        "commandId": "short-1", "operationId": "op-s1", "kind": "start", "status": "dispatching",
        "userMessageId": "client-s1", "intentFingerprint": "fp-s1",
        "intent": {
            "prompt": "你好",
            "promptMentions": [],
            "referenceDisplays": [],
            "model": null, "effort": null, "mode": null
        }}}))
        .unwrap();
    present(&view, &actor, cx);
    draw(cx);
    let id = user_part_ids(&actor)[0].clone();
    let sel = leak(format!("agent-user-message:{id}"));
    let short_bubble = cx.debug_bounds(sel).expect("short user message bubble");
    assert!(
        short_bubble.size.width < px(200.),
        "short user message should hug content instead of spanning the column: {short_bubble:?}"
    );
    assert!(
        short_bubble.origin.x > px(viewport_width / 2.),
        "short user message must sit on the right side: {short_bubble:?}"
    );
    assert!(
        (f32::from(short_bubble.right()) - col_right).abs() <= 2.,
        "short user message right edge must align with centered 680px column ({col_right}): {short_bubble:?}"
    );

    // 2. Long plain prompt: wraps inside the 82% right-aligned cap.
    let actor_long = SessionActor::new(ActorOptions::default()).unwrap();
    actor_long
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "long-1", "operationId": "op-l1", "kind": "start", "status": "dispatching",
            "userMessageId": "client-l1", "intentFingerprint": "fp-l1",
            "intent": {
                "prompt": "请帮我把整个对话界面的宽度稍微收窄一点，然后把用户发送的消息气泡改成靠右排布，最后再把下面 Worked for 多少秒的字体放大到跟消息正文差不多大。",
                "promptMentions": [],
                "referenceDisplays": [],
                "model": null, "effort": null, "mode": null
            }}}))
        .unwrap();
    present(&view, &actor_long, cx);
    draw(cx);
    let id_long = user_part_ids(&actor_long)[0].clone();
    let sel_long = leak(format!("agent-user-message:{id_long}"));
    let long_bubble = cx.debug_bounds(sel_long).expect("long user message bubble");
    assert!(
        long_bubble.size.width <= px(col_max * 0.82 + 2.),
        "long user message must stay within 82% of the 680px column: {long_bubble:?}"
    );
    assert!(
        long_bubble.origin.x > px(col_left + 100.),
        "long user message must stay indented from the left edge: {long_bubble:?}"
    );
    assert!(
        (f32::from(long_bubble.right()) - col_right).abs() <= 2.,
        "long user message right edge must align with centered 680px column ({col_right}): {long_bubble:?}"
    );
    // Taller than the one-line bubble by most of a line, at any text size.
    assert!(
        long_bubble.size.height > short_bubble.size.height * 1.4,
        "long user message must wrap across multiple lines: {long_bubble:?}"
    );

    // 3. Short prompt with @mention: stays compact and right-aligned.
    let actor_mention = SessionActor::new(ActorOptions::default()).unwrap();
    let prompt = "Check @README.md";
    let start = prompt.find("@README.md").unwrap();
    let end = start + "@README.md".len();
    actor_mention
        .dispatch(json!({"type": "command.received", "command": {
            "commandId": "m-1", "operationId": "op-m1", "kind": "start", "status": "dispatching",
            "userMessageId": "client-m1", "intentFingerprint": "fp-m1",
            "intent": {
                "prompt": prompt,
                "promptMentions": [{"referenceId": "file-1", "start": start, "end": end}],
                "referenceDisplays": [
                    {"id": "file-1", "kind": "workspace-file", "displayName": "README.md", "relativePath": "README.md"}
                ],
                "model": null, "effort": null, "mode": null
            }}}))
        .unwrap();
    present(&view, &actor_mention, cx);
    draw(cx);
    let id_m = user_part_ids(&actor_mention)[0].clone();
    let sel_m = leak(format!("agent-user-message:{id_m}"));
    let mention_bubble = cx.debug_bounds(sel_m).expect("mention user message bubble");
    assert!(
        mention_bubble.origin.x > px(viewport_width / 2.),
        "short mention prompt must sit on the right side: {mention_bubble:?}"
    );
    assert!(
        (f32::from(mention_bubble.right()) - col_right).abs() <= 2.,
        "short mention prompt right edge must align with centered 680px column ({col_right}): {mention_bubble:?}"
    );

    // 4. Turn summary ("Worked for ...") sits at the TOP of the turn (above
    //    the answer), aligns on the centered 680px column, and expands into
    //    the 4-lane timeline chart & table on click.
    let actor_summary = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "timed", "payload": {"restored": true}}),
        json!({"type": "assistant.completed", "turnId": "timed", "itemId": "ans", "payload": {"text": "All done."}}),
        json!({"type": "turn.completed", "turnId": "timed", "payload": {"restored": true, "durationMs": 62_000}}),
    ] {
        actor_summary
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    }
    present(&view, &actor_summary, cx);
    draw(cx);
    let summary = cx
        .debug_bounds("agent-turn-summary:Worked for 1m 2s")
        .expect("turn summary row");
    let answer = cx
        .debug_bounds("agent-markdown-lang:en")
        .expect("assistant answer below top turn header");
    assert!(
        summary.origin.y < answer.origin.y,
        "Worked for header must sit at the TOP of the turn above the answer: summary={summary:?} answer={answer:?}"
    );
    assert!(
        f32::from(summary.size.height) <= 30.,
        "Collapsed Worked for header must remain one compact row: {summary:?}"
    );
    assert!(
        (f32::from(summary.origin.x) - col_left).abs() <= 12.,
        "Worked for summary must align with centered 680px column left ({col_left}): {summary:?}"
    );
    assert!(
        f32::from(summary.size.width) <= col_max + 22.,
        "Worked for summary must stay within centered 680px column: {summary:?}"
    );

    // Clicking the top bar opens the timeline chart smoothly along the 220ms
    // disclosure curve; once settled, clicking Table switches to table view.
    assert!(cx.debug_bounds("agent-turn-timeline-chart").is_none());
    cx.simulate_click(summary.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-turn-timeline-chart").is_some(),
        "clicking Worked for expands the swimlane timeline"
    );
    std::thread::sleep(
        crate::ui::motion::DISCLOSURE_DURATION + std::time::Duration::from_millis(25),
    );
    draw(cx);
    let table_btn = cx
        .debug_bounds("agent-turn-timeline-table-toggle")
        .expect("Table toggle button");
    cx.simulate_click(table_btn.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-turn-timeline-table").is_some(),
        "clicking Table switches the expanded card into tabular breakdown view"
    );
}

#[gpui::test]
fn timeline_and_tool_detail_cards_align_right_edges_cleanly(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| {
        let v = TranscriptView::new(cx);
        v.model.borrow_mut().reduce_motion = true;
        v
    });
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "t-align", "emittedAt": "2026-12-04T00:00:00.000Z", "payload": {}}),
        json!({"type": "tool.completed", "turnId": "t-align", "itemId": "command-1", "emittedAt": "2026-12-04T00:00:03.000Z", "payload": {"kind": "command", "command": "echo hello", "output": "hello\n", "exitCode": 0, "durationMs": 1200}}),
        json!({"type": "assistant.completed", "turnId": "t-align", "itemId": "ans-1", "emittedAt": "2026-12-04T00:00:05.000Z", "payload": {"text": "Done."}}),
        json!({"type": "turn.completed", "turnId": "t-align", "emittedAt": "2026-12-04T00:00:05.000Z", "payload": {"durationMs": 5000}}),
    ] {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    let summary = cx
        .debug_bounds("agent-turn-summary:Worked for 5s")
        .expect("turn summary");
    cx.simulate_click(summary.center(), Modifiers::none());
    draw(cx);

    let step = cx
        .debug_bounds("agent-step:activity:command-1")
        .expect("command step row");
    cx.simulate_click(step.center(), Modifiers::none());
    draw(cx);

    let timeline_card = cx
        .debug_bounds("agent-turn-timeline-card")
        .expect("expanded timeline card");
    let detail_card = cx
        .debug_bounds("agent-step-detail:activity:command-1")
        .expect("expanded command detail card");
    // Detail wrapper is `mx(4)` outer + `tool_detail_surface` has `mx(6)` inside it,
    // so the visual surface sits 6px inside `detail_card`'s right edge while
    // `timeline_card` sits directly at `CONTENT_INSET` (`10px`).
    let visual_detail_right = f32::from(detail_card.right()) - 6.;
    let timeline_right = f32::from(timeline_card.right());
    assert!(
        (visual_detail_right - timeline_right).abs() < 1.0,
        "expanded tool detail card right edge ({visual_detail_right}) must align with timeline card right edge ({timeline_right})"
    );

    // Editing only chat/activity.rs must invalidate measured rows without
    // discarding either open disclosure. The body may precede its header.
    use po_ui_templates::ui::{ActivityLayouts, ActivityKind, column, row};
    for height in [38., 57.] {
        let mut skin = (*crate::features::ui_templates::soda_skin()).clone();
        skin.activity = Some(std::sync::Arc::new(
            ActivityLayouts::compile(false, |cx| match cx.kind() {
                ActivityKind::Timeline => row().child(cx.title()).child(cx.ribbon()),
                ActivityKind::Command => column()
                    .child(cx.body())
                    .child(row().h(height).child(cx.summary()).child(cx.duration())),
                _ => cx.default_view(),
            })
            .unwrap(),
        ));
        view.update(cx, |v, cx| v.set_skin(std::sync::Arc::new(skin), cx));
        draw(cx);
        let header = cx.debug_bounds("agent-step:activity:command-1").unwrap();
        assert_eq!(header.size.height, px(height));
        let detail = cx
            .debug_bounds("agent-step-detail:activity:command-1")
            .unwrap();
        assert!(detail.bottom() <= header.top());
        assert!(cx.debug_bounds("agent-turn-timeline-card").is_some());
    }
    let summary = cx.debug_bounds("agent-turn-summary:Worked for 5s").unwrap();
    cx.simulate_click(summary.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-turn-timeline-card").is_none());
    assert!(
        cx.debug_bounds("agent-step-detail:activity:command-1")
            .is_some()
    );
}

#[gpui::test]
fn short_conversation_never_shows_jump_to_latest_and_long_conversation_centers_it(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));

    // 1. Short conversation (fits easily in viewport): upward scroll NEVER spawns jump-latest.
    let short_actor = SessionActor::new(ActorOptions::default()).unwrap();
    short_actor
        .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
            session_id: "s-short".into(),
            runtime_id: "agent".into(),
            provider_session_id: None,
            event: json!({"type": "assistant.completed", "turnId": "t1", "itemId": "a1", "payload": {"text": "Short answer."}}),
        })
        .unwrap();
    present(&view, &short_actor, cx);
    draw(cx);
    let viewport = view.read_with(cx, |v, _| v.list.viewport_bounds());
    cx.simulate_event(ScrollWheelEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
        ..Default::default()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-jump-latest").is_none(),
        "short non-overflowing conversation must never display Jump to latest"
    );

    // 2. Long conversation scrolled well up (> 96px): Jump to latest appears horizontally centered.
    let long_actor = SessionActor::new(ActorOptions::default()).unwrap();
    for i in 0..35 {
        long_actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "s-long".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event: json!({"type": "assistant.completed", "turnId": format!("t-{i}"), "itemId": format!("a-{i}"), "payload": {"text": format!("Paragraph {i}\n\nMore detail here.")}}),
            })
            .unwrap();
    }
    present(&view, &long_actor, cx);
    draw(cx);
    let viewport = view.read_with(cx, |v, _| v.list.viewport_bounds());
    cx.simulate_event(ScrollWheelEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(240.))),
        ..Default::default()
    });
    draw(cx);
    let jump = cx
        .debug_bounds("agent-jump-latest")
        .expect("Jump to latest button when scrolled far up");
    let vp_center_x = f32::from(viewport.center().x);
    let btn_center_x = f32::from(jump.center().x);
    assert!(
        (btn_center_x - vp_center_x).abs() <= 2.0,
        "Jump to latest button must be horizontally centered ({btn_center_x} vs {vp_center_x})"
    );
}

/// Regression test for single-tree `DisclosureReveal`: during expand and
/// collapse animations (`0 < openness < 1`), the timeline card and its
/// `flex_1()` swimlane bar tracks MUST preserve 100% exact final width on
/// every frame (never shrink-wrapping to `0px` and snapping wide after settle).
#[gpui::test]
fn timeline_card_and_bars_keep_full_width_on_every_animation_frame(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.update(|window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
    });
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "t-anim", "emittedAt": "2026-12-04T00:00:00.000Z", "payload": {}}),
        json!({"type": "tool.completed", "turnId": "t-anim", "itemId": "command-1", "emittedAt": "2026-12-04T00:00:04.000Z", "payload": {"kind": "command", "command": "echo hi", "output": "hi\n", "exitCode": 0, "durationMs": 2000}}),
        json!({"type": "assistant.completed", "turnId": "t-anim", "itemId": "ans-1", "emittedAt": "2026-12-04T00:00:06.000Z", "payload": {"text": "Done."}}),
        json!({"type": "turn.completed", "turnId": "t-anim", "emittedAt": "2026-12-04T00:00:06.000Z", "payload": {"durationMs": 6000}}),
    ] {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    let row_id = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .find(|r| r.row.kind == "turn-summary")
            .unwrap()
            .row
            .id
            .clone()
    });
    // Start a deterministic controlled open transition (`openness = 0.0 -> 0.5 -> 1.0`).
    view.update(cx, |v, cx| {
        {
            let mut m = v.model.borrow_mut();
            m.open_turn_timelines.insert(row_id.clone());
            m.disclosures
                .set_controlled_target(format!("turn-timeline:{row_id}"), &row_id, true);
        }
        v.splice_row(&row_id, cx);
        cx.notify();
    });
    // Frame 0 (openness = 0): inner absolute stretch wrapper measures natural height
    // at 100% full width.
    draw(cx);
    let frame0_card = cx
        .debug_bounds("agent-turn-timeline-card")
        .expect("card laid out on frame 0");
    let frame0_track = cx
        .debug_bounds("agent-turn-timeline-track")
        .expect("bar track laid out on frame 0");

    // Advance halfway (`openness = 0.5`): card & bar track must ALREADY have full width!
    view.update(cx, |v, cx| {
        v.model
            .borrow_mut()
            .disclosures
            .advance_all(crate::ui::motion::DISCLOSURE_DURATION / 2);
        v.splice_row(&row_id, cx);
        cx.notify();
    });
    draw(cx);
    let mid_card = cx
        .debug_bounds("agent-turn-timeline-card")
        .expect("card laid out mid-animation");
    let mid_track = cx
        .debug_bounds("agent-turn-timeline-track")
        .expect("bar track laid out mid-animation");

    // Finish animation (`openness = 1.0`, settled normal flow).
    view.update(cx, |v, cx| {
        v.model
            .borrow_mut()
            .disclosures
            .advance_all(crate::ui::motion::DISCLOSURE_DURATION);
        v.splice_row(&row_id, cx);
        cx.notify();
    });
    draw(cx);
    let settled_card = cx
        .debug_bounds("agent-turn-timeline-card")
        .expect("card settled");
    let settled_track = cx
        .debug_bounds("agent-turn-timeline-track")
        .expect("bar track settled");

    assert!(
        f32::from(settled_track.size.width) > 300.,
        "settled swimlane bar track must span remaining card width: {settled_track:?}"
    );
    assert!(
        (f32::from(frame0_card.size.width) - f32::from(settled_card.size.width)).abs() < 0.5,
        "frame-0 card width ({:?}) must equal settled width ({:?})",
        frame0_card.size.width,
        settled_card.size.width
    );
    assert!(
        (f32::from(mid_card.size.width) - f32::from(settled_card.size.width)).abs() < 0.5,
        "mid-animation card width ({:?}) must equal settled width ({:?})",
        mid_card.size.width,
        settled_card.size.width
    );
    assert!(
        (f32::from(frame0_track.size.width) - f32::from(settled_track.size.width)).abs() < 0.5,
        "frame-0 bar track width ({:?}) must equal settled width ({:?})",
        frame0_track.size.width,
        settled_track.size.width
    );
    assert!(
        (f32::from(mid_track.size.width) - f32::from(settled_track.size.width)).abs() < 0.5,
        "mid-animation bar track width ({:?}) must equal settled width ({:?})",
        mid_track.size.width,
        settled_track.size.width
    );
}

#[gpui::test]
fn user_and_assistant_messages_reserve_footer_with_timestamp_and_raw_copy(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    cx.update(|window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
    });

    let raw_prompt = "antigravity这个是咋回事？";
    let raw_markdown =
        "Antigravity 连接失败，显示 `No Model Selected`。\n\n**修复步骤**：先按 `⌘Q` 退出。";
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({
            "type": "turn.started",
            "turnId": "t-footer",
            "emittedAt": "2026-12-04T06:37:00.000Z",
            "payload": {"prompt": raw_prompt, "userMessageId": "u-footer"}
        }),
        json!({
            "type": "assistant.completed",
            "turnId": "t-footer",
            "itemId": "a-footer",
            "emittedAt": "2026-12-04T06:38:00.000Z",
            "payload": {"text": raw_markdown}
        }),
        json!({
            "type": "turn.completed",
            "turnId": "t-footer",
            "emittedAt": "2026-12-04T06:38:00.000Z",
            "payload": {"durationMs": 60_000}
        }),
    ] {
        actor
            .append_event(po_agent::agent::domain::agent_session_actor::EventInput {
                session_id: "session".into(),
                runtime_id: "agent".into(),
                provider_session_id: None,
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    let (user_id, assistant_id) = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let u = m
            .parts
            .values()
            .find(|p| p.kind == "user")
            .expect("user part")
            .id
            .clone();
        let a = m
            .parts
            .values()
            .find(|p| p.kind == "assistant")
            .expect("assistant part")
            .id
            .clone();
        (u, a)
    });
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };

    // 1. User message reserves a fixed-height right-aligned footer with time + copy.
    let user_bubble = cx
        .debug_bounds(leak(format!("agent-user-message:{user_id}")))
        .expect("user bubble");
    let user_footer = cx
        .debug_bounds(leak(format!("agent-user-footer:{user_id}")))
        .expect("reserved user footer slot");
    let user_time = cx
        .debug_bounds(leak(format!("agent-user-timestamp:{user_id}")))
        .expect("user timestamp");
    let user_copy = cx
        .debug_bounds(leak(format!("agent-user-copy:{user_id}")))
        .expect("user copy button");
    assert!(
        user_footer.top() >= user_bubble.bottom() && user_footer.size.height >= px(20.),
        "user footer must reserve space directly below bubble ({user_footer:?} vs {user_bubble:?})"
    );
    assert!(
        user_time.right() <= user_copy.left(),
        "user footer puts timestamp before copy button on the right ({user_time:?} vs {user_copy:?})"
    );

    // 2. AI reply reserves a fixed-height left-aligned footer with copy + time.
    let ai_footer = cx
        .debug_bounds(leak(format!("agent-assistant-footer:{assistant_id}")))
        .expect("reserved AI footer slot");
    let ai_copy = cx
        .debug_bounds(leak(format!("agent-assistant-copy:{assistant_id}")))
        .expect("AI copy button");
    let ai_time = cx
        .debug_bounds(leak(format!("agent-assistant-timestamp:{assistant_id}")))
        .expect("AI timestamp");
    assert!(
        ai_footer.size.height >= px(20.),
        "AI footer must reserve space directly below reply ({ai_footer:?})"
    );
    assert!(
        ai_copy.right() <= ai_time.left(),
        "AI footer puts copy button before timestamp on the left ({ai_copy:?} vs {ai_time:?})"
    );

    // 3. Clicking user copy writes the exact raw user prompt to clipboard.
    cx.simulate_click(user_copy.center(), Modifiers::none());
    draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(raw_prompt.to_string()),
        "user copy must write exact raw prompt"
    );

    // 4. Clicking AI copy writes the exact raw Markdown source (not stripped text).
    cx.simulate_click(ai_copy.center(), Modifiers::none());
    draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(raw_markdown.to_string()),
        "AI copy must preserve exact raw Markdown source"
    );
}

#[gpui::test]
fn afterglow_copy_targets_code_and_original_message_separately(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let raw = "**Example**\n\n```rust\nfn hi() {}\n```";
    view.update(cx, |v, cx| {
        v.set_skin(crate::features::ui_templates::afterglow_skin(), cx)
    });
    show(&view, answers([raw.to_owned()]), cx);
    draw(cx);
    let part = view.read_with(cx, |v, _| v.model.borrow().rows[0].part_ids[0].clone());
    assert!(cx.debug_bounds("agent-template-avatar").is_some());
    let code = cx.debug_bounds("agent-code-copy").unwrap();
    let lang = cx.debug_bounds("agent-code-language:rust").unwrap();
    assert!(code.left() > lang.right());
    cx.simulate_click(code.center(), Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
        Some("fn hi() {}")
    );
    draw(cx);
    let copy = cx
        .debug_bounds(leak(format!("agent-assistant-copy:{part}")))
        .unwrap();
    cx.simulate_click(copy.center(), Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
        Some(raw)
    );
}

/// A reply that speaks, works, then answers: the text said before the work
/// is one part of the reply and carries no Copy / time footer, only the
/// answer that ends the reply does, and the steps sit in the same space
/// above as below them.
#[gpui::test]
fn work_inside_a_reply_sits_in_even_space_and_only_the_answer_has_a_footer(
    cx: &mut TestAppContext,
) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.update(|window, cx| {
        window.resize(size(px(900.), px(800.)));
        window.bounds_changed(cx);
    });
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "t", "payload": {"prompt": "Teach me the loop"}}),
        json!({"type": "assistant.completed", "turnId": "t", "itemId": "a-before",
            "payload": {"text": "Let me save a teaching copy on the Desktop."}}),
        json!({"type": "tool.completed", "turnId": "t", "itemId": "tool-ls",
            "payload": {"kind": "command", "label": "ls", "detail": {"command": "ls"}, "output": "steps.py"}}),
        json!({"type": "tool.completed", "turnId": "t", "itemId": "tool-edit",
            "payload": {"kind": "file-change", "tool": "edit",
                "changes": [{"path": "steps.py", "additions": 1, "deletions": 0, "diff": "@@ -0,0 +1,1 @@\n+print(1)"}]}}),
        json!({"type": "assistant.completed", "turnId": "t", "itemId": "a-after",
            "payload": {"text": "Done. Run it with python3 steps.py."}}),
        json!({"type": "turn.completed", "turnId": "t", "payload": {"durationMs": 2000}}),
    ] {
        actor
            .append_event(EventInput {
                session_id: "s".into(),
                runtime_id: "codex".into(),
                provider_session_id: Some("native".into()),
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    let (before, after, first_step, last_step) = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let by_text = |needle: &str| {
            m.parts
                .values()
                .find(|p| p.kind == "assistant" && p.text.contains(needle))
                .unwrap_or_else(|| panic!("assistant part {needle}"))
                .id
                .clone()
        };
        let mut steps: Vec<_> = m
            .parts
            .values()
            .filter(|p| matches!(p.kind.as_str(), "command" | "file-change"))
            .collect();
        steps.sort_by_key(|p| p.sequence);
        assert_eq!(steps.len(), 2, "two steps between the texts");
        (
            by_text("teaching copy"),
            by_text("Run it"),
            steps[0].id.clone(),
            steps[1].id.clone(),
        )
    });
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    fn bounds(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
        cx.debug_bounds(Box::leak(selector.clone().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    }

    assert!(
        cx.debug_bounds(leak(format!("agent-assistant-footer:{before}")))
            .is_none(),
        "text said before the work reserves no footer"
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-assistant-footer:{after}")))
            .is_some(),
        "the answer that ends the reply keeps its footer"
    );

    // Settled, the two steps fold in place into one sentence.
    let row = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        m.rows
            .iter()
            .find(|r| r.tool_group)
            .map(|r| r.row.id.clone())
            .expect("a tool group")
    });
    assert!(
        cx.debug_bounds(leak(format!("agent-step:{first_step}")))
            .is_none(),
        "folded, the steps are not drawn"
    );
    let before_body = bounds(cx, format!("agent-assistant-body:{before}"));
    let after_body = bounds(cx, format!("agent-assistant-body:{after}"));
    let work = bounds(cx, format!("agent-work-fold:{row}"));
    let above = f32::from(work.top() - before_body.bottom());
    let below = f32::from(after_body.top() - work.bottom());
    assert!(
        (above - below).abs() < 0.5,
        "the folded work sits in the same space above ({above}) as below ({below})"
    );
    assert!(
        (15.5..=16.5).contains(&above),
        "text and work keep the expanded work gap (above a paragraph break): {above}"
    );

    // Opened, it shows each step, and the answer keeps the same gap.
    cx.simulate_click(work.center(), Modifiers::none());
    draw(cx);
    let first = bounds(cx, format!("agent-step:{first_step}"));
    let last = bounds(cx, format!("agent-step:{last_step}"));
    let after_body = bounds(cx, format!("agent-assistant-body:{after}"));
    assert!(
        first.top() > work.top(),
        "the steps open under the sentence"
    );
    let below_open = f32::from(after_body.top() - last.bottom());
    assert!(
        (below_open - below).abs() < 0.5,
        "opened, the steps keep the work gap below ({below_open} vs {below})"
    );
}

#[gpui::test]
fn turn_template_preserves_both_native_rows_through_streaming_and_revert(cx: &mut TestAppContext) {
    use po_ui_templates::ui::{self, Overrides, prelude::*};
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    let apply = |view: &Entity<TranscriptView>, cx: &mut VisualTestContext, split: bool| {
        let mut skin = (*crate::features::ui_templates::official()).clone();
        if split {
            let scene = ui::Scene::render(
                &Default::default(),
                Overrides {
                    turn: |ui, t| {
                        row()
                            .gap(px(8.))
                            .child(
                                column()
                                    .w(px(210.))
                                    .child(ui.user_message(t))
                                    .child(ui.activity(t)),
                            )
                            .child(ui.assistant_message(t).flex_1())
                    },
                    ..Default::default()
                },
            );
            skin.scene = Some(std::sync::Arc::new(scene));
        }
        view.update(cx, |v, cx| v.set_skin(std::sync::Arc::new(skin), cx));
        draw(cx);
    };
    let mut events = vec![
        json!({"type":"turn.started","turnId":"t1","payload":{"prompt":"Hello"}}),
        json!({"type":"assistant.delta","turnId":"t1","itemId":"a","payload":{"delta":"Hi there"}}),
    ];
    apply(&view, cx, true);
    show(&view, projected(events.clone()), cx);
    events.push(json!({"type":"assistant.completed","turnId":"t1","itemId":"a","payload":{"text":"Hi there"}}));
    events.push(json!({"type":"turn.completed","turnId":"t1","payload":{}}));
    show(&view, projected(events), cx);
    let ids = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .filter(|r| matches!(r.row.kind.as_str(), "assistant" | "user"))
            .map(|r| r.row.id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(ids.len(), 2);
    let positions = |cx: &mut VisualTestContext| {
        ids.iter()
            .map(|id| {
                let label = Box::leak(format!("agent-row:{id}").into_boxed_str());
                cx.debug_bounds(label)
                    .unwrap_or_else(|| panic!("missing {id}"))
            })
            .collect::<Vec<_>>()
    };
    let split = positions(cx);
    assert!(split[1].left() > split[0].left());
    // Around the composition limit the entire turn must fall back together.
    view.read_with(cx, |v, _| {
        let mut model = v.model.borrow_mut();
        let saved = model.rows.clone();
        let first = model.rows[0].clone();
        std::sync::Arc::make_mut(&mut model.rows).resize(64, first.clone());
        assert_eq!(model.composed_range(63), Some(0..64));
        std::sync::Arc::make_mut(&mut model.rows).push(first);
        for index in 0..65 {
            assert!(model.composed_range(index).is_none());
        }
        model.rows = saved;
    });
    apply(&view, cx, false);
    let original = positions(cx);
    assert_eq!(original[0].left(), original[1].left());
    assert!(original[1].top() > original[0].top());
}

/// Cross-turn breaks (previous turn's answer -> next user bubble) sit clearly
/// wider than same-turn prompt-to-answer spacing (user bubble -> its answer),
/// so every Q&A pair visually groups together instead of inverting hierarchy.
#[gpui::test]
fn cross_turn_break_is_wider_than_same_turn_prompt_to_answer(cx: &mut TestAppContext) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.update(|window, cx| {
        window.resize(size(px(900.), px(800.)));
        window.bounds_changed(cx);
    });
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "t1", "payload": {"prompt": "First question"}}),
        json!({"type": "assistant.completed", "turnId": "t1", "itemId": "a1",
            "payload": {"text": "First answer."}}),
        json!({"type": "turn.completed", "turnId": "t1", "payload": {"durationMs": 500}}),
        json!({"type": "turn.started", "turnId": "t2", "payload": {"prompt": "Second question"}}),
        json!({"type": "assistant.completed", "turnId": "t2", "itemId": "a2",
            "payload": {"text": "Second answer."}}),
    ] {
        actor
            .append_event(EventInput {
                session_id: "s".into(),
                runtime_id: "codex".into(),
                provider_session_id: Some("native".into()),
                event,
            })
            .unwrap();
    }
    // Settled turn 2 without timing/summary (as in restored native history):
    // no `turn-live` or `turn-summary` row sits between `u2` and `a2`.
    let mut projection = AgentProjection::project(&actor.snapshot().display, None).unwrap();
    projection.running_turn_id = None;
    show(&view, projection, cx);

    let (u1_id, t1_summary_row, a1_id, u2_id, a2_id) = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let find = |kind: &str, needle: &str| {
            m.parts
                .values()
                .find(|p| p.kind == kind && p.text.contains(needle))
                .unwrap_or_else(|| panic!("part {kind}:{needle}"))
                .id
                .clone()
        };
        let t1_summary = m
            .rows
            .iter()
            .find(|r| r.row.kind == "turn-summary" && r.row.turn_id.as_deref() == Some("t1"))
            .expect("t1 hoisted turn-summary row")
            .row
            .id
            .clone();
        (
            find("user", "First question"),
            t1_summary,
            find("assistant", "First answer"),
            find("user", "Second question"),
            find("assistant", "Second answer"),
        )
    });
    fn bounds(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
        cx.debug_bounds(Box::leak(selector.clone().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    }
    let u1 = bounds(cx, format!("agent-user-message:{u1_id}"));
    let t1_summary = bounds(cx, format!("agent-row:{t1_summary_row}"));
    let a1 = bounds(cx, format!("agent-assistant-body:{a1_id}"));
    let u2 = bounds(cx, format!("agent-user-message:{u2_id}"));
    let a2 = bounds(cx, format!("agent-assistant-body:{a2_id}"));
    let cross_turn = f32::from(u2.top() - a1.bottom());
    let same_turn_with_summary = f32::from(t1_summary.top() - u1.bottom());
    let same_turn_direct = f32::from(a2.top() - u2.bottom());
    assert!(
        cross_turn >= same_turn_direct + 16.,
        "cross-turn gap ({cross_turn}) must sit clearly wider than direct same-turn Q&A gap ({same_turn_direct})"
    );
    assert!(
        cross_turn >= same_turn_with_summary + 16.,
        "cross-turn gap ({cross_turn}) must sit clearly wider than same-turn prompt-to-summary gap ({same_turn_with_summary})"
    );
}

/// The collapsed `Working for ...` / `Worked for ...` header keeps the first
/// screen quiet: the timeline ribbon only appears once expanded, and a
/// streaming reply waiting on its first paragraph never paints a stray `…` line.
#[gpui::test]
fn collapsed_working_header_hides_ribbon_and_empty_stream_draws_no_ellipsis(
    cx: &mut TestAppContext,
) {
    use po_agent::agent::domain::agent_session_actor::EventInput;
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.update(|window, cx| {
        window.resize(size(px(900.), px(600.)));
        window.bounds_changed(cx);
    });
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in [
        json!({"type": "turn.started", "turnId": "t0", "payload": {"prompt": "Hi"}}),
        json!({"type": "assistant.completed", "turnId": "t0", "itemId": "a0", "payload": {"text": "Hello!"}}),
        json!({"type": "turn.completed", "turnId": "t0", "payload": {"durationMs": 500}}),
    ] {
        actor
            .append_event(EventInput {
                session_id: "s".into(),
                runtime_id: "codex".into(),
                provider_session_id: Some("native".into()),
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    // Second turn starts streaming an unfinished first paragraph (gated to `""`).
    for event in [
        json!({"type": "turn.started", "turnId": "t1", "payload": {"prompt": "Explain Fibonacci"}}),
        json!({"type": "assistant.delta", "turnId": "t1", "itemId": "a1", "payload": {"delta": "斐波那契数列还在生成中"}}),
    ] {
        actor
            .append_event(EventInput {
                session_id: "s".into(),
                runtime_id: "codex".into(),
                provider_session_id: Some("native".into()),
                event,
            })
            .unwrap();
    }
    present(&view, &actor, cx);
    draw(cx);

    // Collapsed: no ribbon bar on the first screen, and no duplicate live-tail row.
    assert!(
        cx.debug_bounds("agent-turn-timeline-ribbon").is_none(),
        "timeline ribbon must stay hidden while collapsed"
    );
    assert!(
        cx.debug_bounds("agent-row:live-tail").is_none(),
        "live-tail must not duplicate the active top-of-turn live status row"
    );

    // Streaming reply waiting for its first paragraph has zero body and row height
    // (no `…` line and no phantom footer/gap void).
    let (streaming_id, streaming_row_id) = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let part_id = m
            .parts
            .values()
            .find(|p| p.kind == "assistant" && p.streaming)
            .expect("streaming assistant part")
            .id
            .clone();
        let row_id = m
            .rows
            .iter()
            .find(|r| r.part_ids.contains(&part_id))
            .expect("streaming assistant row")
            .row
            .id
            .clone();
        (part_id, row_id)
    });
    let body_sel: &'static str =
        Box::leak(format!("agent-assistant-body:{streaming_id}").into_boxed_str());
    let body_bounds = cx.debug_bounds(body_sel).expect("assistant body container");
    assert_eq!(
        f32::from(body_bounds.size.height),
        0.,
        "an empty gated streaming reply must not draw a `…` placeholder line"
    );
    let row_sel: &'static str =
        Box::leak(format!("agent-row:{streaming_row_id}").into_boxed_str());
    let row_bounds = cx.debug_bounds(row_sel).expect("assistant row container");
    assert!(
        f32::from(row_bounds.size.height) <= 24.5,
        "empty streaming assistant row must not reserve a 26px footer or phantom gap (only trailing PAD_BOTTOM=24 if last): {row_bounds:?}"
    );

    // Expanding the live header reveals the ribbon and timeline card inside.
    let live_row = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .find(|r| r.row.kind == "turn-live")
            .expect("live turn header row")
            .row
            .id
            .clone()
    });
    view.update(cx, |v, cx| {
        v.model.borrow_mut().open_turn_timelines.insert(live_row.clone());
        v.splice_row(&live_row, cx);
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-turn-timeline-ribbon").is_some(),
        "expanding Working reveals the timeline ribbon inside the card"
    );
    assert!(
        cx.debug_bounds("agent-turn-timeline-card").is_some(),
        "expanding Working reveals the swimlane timeline card"
    );
}
