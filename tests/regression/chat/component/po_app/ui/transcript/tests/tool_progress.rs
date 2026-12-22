//! Input comes through the real event reducer, including out-of-order completions.
use super::*;
use core::prelude::v1::test;

fn batch(commands: usize, tools: usize, active: &[usize]) -> AgentProjection {
    let mut events = vec![
        json!({"type":"turn.started","turnId":"work","payload":{"prompt":"Check the workflow"}}),
    ];
    for i in 0..commands + tools {
        let command = i < commands;
        let running = active.contains(&i);
        events.push(json!({
            "type": if running { "tool.started" } else { "tool.completed" },
            "turnId": "work", "itemId": format!("job-{i}"),
            "payload": {
                "kind": if command { "command" } else { "tool" },
                "tool": if command { "bash" } else { "github.fetch_workflow_job_logs" },
                "label": if command { "bash" } else { "Fetch Workflow Job Logs" },
                "status": if running { "running" } else { "completed" },
                "input": {"command": format!("echo {i}")}
            }
        }));
    }
    projected(events)
}

fn setup(cx: &mut TestAppContext) -> (Entity<TranscriptView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new(cx));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = true);
    cx.simulate_resize(size(px(720.), px(940.)));
    (view, cx)
}

fn render(view: &Entity<TranscriptView>, cx: &mut VisualTestContext, p: AgentProjection) {
    view.update(cx, |v, cx| {
        v.set_input(
            TranscriptInput {
                projection: p,
                working: true,
                ..Default::default()
            },
            cx,
        )
    });
    draw(cx);
    draw(cx);
}

fn selectors(
    view: &Entity<TranscriptView>,
    cx: &mut VisualTestContext,
) -> (&'static str, Vec<&'static str>) {
    view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let row = m.rows.iter().find(|r| r.tool_group).unwrap();
        (
            leak(format!("agent-work-fold:{}", row.row.id)),
            row.part_ids
                .iter()
                .map(|id| leak(format!("agent-step:{id}")))
                .collect(),
        )
    })
}

#[test]
fn a_burst_commits_counts_on_a_deadline_without_losing_events() {
    use crate::features::chat_session::domain::tool_progress::*;
    use std::time::Instant;
    crate::localization::set_current("en");
    let mut clock = ToolProgress::default();
    let mut tools: Vec<_> = batch(24, 12, &[34, 35])
        .parts
        .iter()
        .filter(|p| matches!(p.kind.as_str(), "command" | "tool"))
        .cloned()
        .collect();
    let now = Instant::now();
    assert_eq!(
        clock.observe(Some("work"), tools.iter().map(AsRef::as_ref), now),
        Some(now + PROGRESS_INTERVAL)
    );
    assert_eq!(clock.summary(&tools), "Ran 24 commands, used 10 tools");
    std::sync::Arc::make_mut(&mut tools[35]).status = "completed".into();
    clock.observe(Some("work"), tools.iter().map(AsRef::as_ref), now);
    assert!(clock.focus.is_none());
    assert_eq!(clock.summary(&tools), "Ran 24 commands, used 10 tools");
    clock.observe(
        Some("work"),
        tools.iter().map(AsRef::as_ref),
        now + PROGRESS_INTERVAL,
    );
    assert_eq!(clock.focus.as_ref(), Some(&tools[34].id));
    assert_eq!(clock.summary(&tools), "Ran 24 commands, used 11 tools");
}

#[gpui::test]
fn a_new_parallel_batch_never_spills_the_previous_steps(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    render(&view, cx, batch(24, 10, &[]));
    let (fold, history) = selectors(&view, cx);
    assert_eq!(history.len(), 34);
    let before = cx.debug_bounds(fold).unwrap();
    for (count, active) in [
        (11, vec![34]),
        (12, vec![34, 35]),
        (22, (34..46).collect()),
        (22, vec![34, 39]),
        (22, vec![34]),
        (22, vec![]),
        (23, vec![46]),
    ] {
        render(&view, cx, batch(24, count, &active));
        let summary = cx
            .debug_bounds(fold)
            .expect("progress must never remove the history disclosure");
        assert_eq!(summary.size.height, before.size.height);
        let (same, steps) = selectors(&view, cx);
        assert_eq!(same, fold);
        assert_eq!(steps.len(), 24 + count);
        let visible: Vec<_> = steps
            .iter()
            .enumerate()
            .filter_map(|(i, id)| cx.debug_bounds(id).map(|_| i))
            .collect();
        assert!(visible.is_empty(), "no extra preview row");
        assert_eq!(summary, before);
    }
}

#[gpui::test]
fn only_the_current_tool_verb_moves_without_reflowing_the_group(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = false);
    let live = batch(3, 0, &[0, 1, 2]);
    render(&view, cx, live.clone());
    let (fold, steps) = selectors(&view, cx);
    let verbs = view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        m.rows
            .iter()
            .find(|r| r.tool_group)
            .unwrap()
            .part_ids
            .iter()
            .map(|id| leak(format!("agent-tool-sheen:{id}")))
            .collect::<Vec<_>>()
    });
    let row = cx.debug_bounds(fold).unwrap();
    let advance = |cx: &mut VisualTestContext, ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        draw(cx);
    };
    advance(cx, 299);
    assert!(verbs.iter().all(|id| cx.debug_bounds(id).is_none()));
    advance(cx, 1);
    let oldest = cx
        .debug_bounds(verbs[0])
        .expect("oldest command owns motion");
    assert!(oldest.left() > row.left() && oldest.right() < row.right());
    for ms in [90, 470, 880, 900, 610] {
        advance(cx, ms);
        assert_eq!(cx.debug_bounds(verbs[0]), Some(oldest));
        assert_eq!(cx.debug_bounds(fold), Some(row));
        assert!(steps.iter().all(|id| cx.debug_bounds(id).is_none()));
    }
    let toggle = cx.debug_bounds(fold).unwrap().center();
    cx.simulate_click(toggle, Modifiers::none());
    draw(cx);
    for (index, step) in steps.iter().enumerate() {
        assert!(cx.debug_bounds(step).is_some());
        assert_eq!(cx.debug_bounds(verbs[index]).is_some(), index == 0);
    }
    render(&view, cx, batch(3, 0, &[1, 2]));
    assert!(cx.debug_bounds(verbs[1]).is_some());
    assert!(cx.debug_bounds(verbs[0]).is_none());
    render(&view, cx, batch(3, 0, &[]));
    for verb in verbs {
        assert!(cx.debug_bounds(verb).is_none());
    }
}

#[gpui::test]
fn verb_motion_obeys_the_active_turn_connection_and_motion_preference(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let live = batch(1, 0, &[0]);
    view.update(cx, |v, _| v.model.borrow_mut().reduce_motion = false);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    render(&view, cx, live.clone());
    let id = live
        .parts
        .iter()
        .find(|p| p.kind == "command")
        .unwrap()
        .id
        .clone();
    let shine = leak(format!("agent-tool-sheen:{id}"));
    let step = leak(format!("agent-step:{id}"));
    let bounds = cx.debug_bounds(step).unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    draw(cx);
    assert!(cx.debug_bounds(shine).is_some());
    let mut disconnected = live.clone();
    disconnected.connection_status = Some(
        serde_json::from_value(json!({
            "state":"reconnecting", "message":"Retrying", "turnId":"work", "sequence":3
        }))
        .unwrap(),
    );
    let mut pending = live.clone();
    let command = pending.parts.iter_mut().find(|p| p.id == id).unwrap();
    std::sync::Arc::make_mut(command).status = "pending".into();
    let mut other = live.clone();
    other.running_turn_id = Some("new-turn".into());
    let mut waiting = live.clone();
    waiting.approvals.push(Default::default());
    for snapshot in [disconnected, pending, other, waiting] {
        render(&view, cx, snapshot);
        assert!(cx.debug_bounds(step).is_some());
        assert!(cx.debug_bounds(shine).is_none());
        render(&view, cx, live.clone());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        draw(cx);
        assert!(cx.debug_bounds(shine).is_some());
    }
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| v.notify_list(cx));
    draw(cx);
    assert!(cx.debug_bounds(shine).is_none());
    assert_eq!(cx.debug_bounds(step), Some(bounds));
}

#[gpui::test]
fn a_manual_fold_choice_survives_completion_and_another_command(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    render(&view, cx, batch(3, 0, &[0, 1, 2]));
    let (fold, steps) = selectors(&view, cx);
    let toggle = |cx: &mut VisualTestContext| {
        let line = cx.debug_bounds(fold).expect("one persistent disclosure");
        cx.simulate_click(line.center(), Modifiers::none());
        draw(cx);
        draw(cx);
    };
    assert!(cx.debug_bounds(steps[0]).is_none());
    toggle(cx);
    for active in [vec![0, 1, 2], vec![0, 2], vec![2], vec![]] {
        render(&view, cx, batch(3, 0, &active));
        for step in &steps {
            assert!(
                cx.debug_bounds(step).is_some(),
                "{step} unexpectedly folded"
            );
        }
    }
    toggle(cx);
    render(&view, cx, batch(4, 0, &[3]));
    assert!(cx.debug_bounds(fold).is_some());
    for step in steps {
        assert!(cx.debug_bounds(step).is_none(), "{step} reopened");
    }
}

#[gpui::test]
fn a_short_call_finishes_without_ever_mounting_a_preview_or_a_second_header(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    render(&view, cx, batch(1, 0, &[0]));
    let id = view.read_with(cx, |v, _| {
        v.model
            .borrow()
            .rows
            .iter()
            .find(|r| r.tool_group)
            .unwrap()
            .row
            .id
            .clone()
    });
    let row = leak(format!("agent-row:{id}"));
    let bounds = cx.debug_bounds(row).unwrap();
    for (n, busy) in [
        (1, vec![]),
        (2, vec![1]),
        (2, vec![]),
        (3, vec![2]),
        (3, vec![]),
    ] {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(45));
        render(&view, cx, batch(n, 0, &busy));
        assert_eq!(cx.debug_bounds(row), Some(bounds));
        assert!(cx.debug_bounds("agent-row:row:turn-live:work").is_none());
        assert!(cx.debug_bounds("agent-row:live-tail").is_none());
        assert!(view.read_with(cx, |v, _| v.model.borrow().progress.focus.is_none()));
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    draw(cx);
    assert_eq!(cx.debug_bounds(row), Some(bounds));
    view.read_with(cx, |v, _| {
        let m = v.model.borrow();
        let group = m.rows.iter().find(|r| r.tool_group).unwrap();
        let parts: Vec<_> = group
            .part_ids
            .iter()
            .map(|id| m.parts[id].clone())
            .collect();
        assert_eq!(m.progress.summary(&parts), "Ran 3 commands");
    });
}

#[test]
fn errors_and_hooks_never_turn_into_success_counts_or_own_motion() {
    use crate::features::chat_session::domain::tool_progress::*;
    use std::time::Instant;
    crate::localization::set_current("en");
    let mut clock = ToolProgress::default();
    let mut tools: Vec<_> = batch(6, 0, &[0, 1])
        .parts
        .iter()
        .filter(|p| p.kind == "command")
        .cloned()
        .collect();
    std::sync::Arc::make_mut(&mut tools[0]).detail =
        serde_json::from_value(json!({"kind":"hook"})).unwrap();
    std::sync::Arc::make_mut(&mut tools[2]).status = "failed".into();
    std::sync::Arc::make_mut(&mut tools[3]).status = "unknown".into();
    std::sync::Arc::make_mut(&mut tools[4]).status = "interrupted".into();
    let now = Instant::now();
    for at in [now, now + PROGRESS_INTERVAL] {
        clock.observe(Some("work"), tools.iter().map(AsRef::as_ref), at);
        assert_eq!(clock.summary(&tools), "Ran 1 command");
        assert_eq!(attention(&tools[2]), Some("agent.status.failed"));
        assert_eq!(attention(&tools[3]), Some("agent.toolStep.unconfirmed"));
        assert_eq!(attention(&tools[4]), Some("agent.status.stopped"));
    }
    assert_eq!(clock.focus.as_ref(), Some(&tools[1].id));
    assert_eq!(clock.concurrent, 1);
    assert_eq!(
        clock.observe(
            None,
            tools.iter().map(AsRef::as_ref),
            now + PROGRESS_INTERVAL
        ),
        None
    );
    assert!(clock.focus.is_none());
}

#[gpui::test]
fn opening_the_first_step_keeps_its_evidence_visible_when_the_next_one_joins(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    render(&view, cx, batch(1, 0, &[0]));
    let (fold, steps) = selectors(&view, cx);
    let step = cx.debug_bounds(steps[0]).unwrap();
    cx.simulate_click(step.center(), Modifiers::none());
    draw(cx);
    let detail = leak(steps[0].replace("agent-step:", "agent-step-detail:"));
    assert!(cx.debug_bounds(detail).is_some());
    render(&view, cx, batch(2, 0, &[1]));
    assert!(cx.debug_bounds(fold).is_some());
    assert!(cx.debug_bounds(detail).is_some());
}
