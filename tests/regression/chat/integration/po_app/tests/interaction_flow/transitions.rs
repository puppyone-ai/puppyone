//! A final run snapshot may still contain its last in-progress tool. History
//! must stay inspectable but must not look or behave like an active run.
use super::*;

const STEP: &str = "agent-step:run-1:tool:call-0";
const DETAIL: &str = "agent-step-detail:run-1:tool:call-0";
const ACTIVE: &str = "agent-tool-active";

fn command(state: &str) -> DurableRun {
    let mut run = permissions(1);
    if state != "waiting" {
        run.state = DurableRunState::Running;
    }
    let tool = &mut run.tools[0];
    tool.name = "bash".into();
    tool.state = state.into();
    tool.input = json!({"command":"pwd"});
    tool.output_text = "/workspace".into();
    run
}

fn end(cx: &mut TestAppContext, phase: &str, final_state: DurableRunState) {
    let (chat, cx) = setup(cx, Some(command(phase)));
    cx.simulate_input("next message");
    assert_eq!(cx.debug_bounds(ACTIVE).is_some(), phase != "waiting");
    click(cx, STEP);
    assert!(cx.debug_bounds(DETAIL).is_some());
    if final_state == DurableRunState::Stopped {
        click(cx, ACTION);
    } else {
        chat.machine.push(|run| run.state = final_state);
        draw(cx);
    }
    assert!(!chat.ctrl.snapshot().running());
    for selector in [LIVE, ALLOW, ACTIVE] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "{phase} -> {final_state:?}: {selector}"
        );
    }
    assert!(cx.debug_bounds(DETAIL).is_some());
    assert_eq!(chat.text(cx), "next message");
    // Settling the presentation must never invent an execution result.
    assert_eq!(chat.machine.current.lock().unwrap().tools[0].state, phase);
    click(cx, STEP);
    // The reversible disclosure uses the native animation timeline, not
    // the executor's virtual clock. Drive frames until it has settled.
    chat.until(cx, |cx| cx.debug_bounds(DETAIL).is_none());
    click(cx, STEP);
    assert!(cx.debug_bounds(DETAIL).is_some());
    assert!(cx.debug_bounds(ACTIVE).is_none());
}

#[gpui::test]
fn stopping_an_executing_command_retires_its_busy_icon_not_its_output(cx: &mut TestAppContext) {
    end(cx, "executing", DurableRunState::Stopped);
}
#[gpui::test]
fn stop_before_approval_retires_the_card_and_step_together(cx: &mut TestAppContext) {
    end(cx, "waiting", DurableRunState::Stopped);
}
#[gpui::test]
fn failure_after_permission_never_leaves_a_spinning_approved_step(cx: &mut TestAppContext) {
    end(cx, "approved", DurableRunState::Failed);
}
#[gpui::test]
fn a_conflicted_command_no_longer_looks_executable(cx: &mut TestAppContext) {
    end(cx, "running", DurableRunState::Conflict);
}
#[gpui::test]
fn an_unknown_outcome_is_not_presented_as_still_executing(cx: &mut TestAppContext) {
    end(cx, "executing", DurableRunState::OutcomeUnknown);
}
#[gpui::test]
fn a_final_answer_without_a_last_tool_patch_stops_the_indicator(cx: &mut TestAppContext) {
    end(cx, "executing", DurableRunState::Succeeded);
}

#[gpui::test]
fn allowing_a_command_keeps_it_active_until_the_real_completion_event(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(command("waiting")));
    click(cx, ALLOW);
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert!(cx.debug_bounds(ACTIVE).is_some());
    chat.machine.push(|r| r.tools[0].state = "executing".into());
    draw(cx);
    assert!(cx.debug_bounds(ACTIVE).is_some());
    chat.machine.push(|r| r.tools[0].state = "completed".into());
    draw(cx);
    assert!(cx.debug_bounds(ACTIVE).is_none());
    assert!(chat.ctrl.snapshot().running());
    click(cx, STEP);
    assert!(cx.debug_bounds(DETAIL).is_some());
}

#[gpui::test]
fn declining_a_command_stops_only_its_indicator_not_the_conversation(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(command("waiting")));
    click(cx, DENY);
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert!(cx.debug_bounds(ACTIVE).is_none());
    assert!(chat.ctrl.snapshot().running());
    assert_eq!(
        chat.machine.current.lock().unwrap().tools[0].state,
        "rejected"
    );
    click(cx, STEP);
    assert!(cx.debug_bounds(DETAIL).is_some());
}

#[gpui::test]
fn refusing_a_delayed_stop_returns_the_unsent_answer_to_the_same_question(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(questions(1)));
    cx.simulate_input("private draft");
    click(cx, OTHER);
    cx.simulate_input("typed answer");
    chat.machine.refuse_once();
    let release = chat.machine.delay(cx);
    click(cx, ACTION);
    assert!(cx.debug_bounds(SKIP).is_none());
    chat.release_and_follow(cx, release);
    assert!(cx.debug_bounds(ERROR).is_some());
    click(cx, CONTINUE);
    assert!(
        cx.debug_bounds(SKIP).is_none(),
        "a refused Stop discarded the typed answer"
    );
    assert_eq!(chat.text(cx), "private draft");
    let controls = chat.machine.controls.lock().unwrap();
    assert!(
        matches!(&controls[1].1,SessionControlAction::ResolveQuestion { answers,.. } if answers[0].answers==["typed answer"])
    );
}

#[gpui::test]
fn dismissing_a_failed_approval_does_not_repeat_or_cancel_the_request(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(permissions(1)));
    chat.machine.refuse_once();
    click(cx, ALLOW);
    assert!(cx.debug_bounds(ERROR).is_some());
    click(cx, "agent-error-dismiss");
    assert!(cx.debug_bounds(ERROR).is_none());
    assert!(cx.debug_bounds(ALLOW).is_some());
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 1);
    click(cx, DENY);
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 2);
    assert!(cx.debug_bounds(ALLOW).is_none());
}

#[gpui::test]
fn replacing_code_in_the_same_message_does_not_mark_the_new_text_as_copied(
    cx: &mut TestAppContext,
) {
    let code = |s: &str| format!("```rust\n{s}\n```\n\n");
    let mut run = running();
    run.assistant_text = code("let x = 1;");
    let (chat, cx) = setup(cx, Some(run));
    let advance = |cx: &mut VisualTestContext| {
        for _ in 0..16 {
            cx.executor().advance_clock(Duration::from_millis(20));
            draw(cx);
        }
    };
    advance(cx);
    click(cx, "agent-code-copy");
    assert!(cx.debug_bounds("agent-code-copied").is_some());
    chat.machine.push(|r| r.assistant_text = code("let x = 2;"));
    draw(cx);
    advance(cx);
    assert!(cx.debug_bounds("agent-code-copy").is_some());
    assert!(cx.debug_bounds("agent-code-copied").is_none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("let x = 1;")
    );
    click(cx, "agent-code-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("let x = 2;")
    );
    chat.machine
        .push(|r| r.assistant_text.push_str("more text\n\n"));
    draw(cx);
    advance(cx);
    assert!(
        cx.debug_bounds("agent-code-copied").is_some(),
        "same source is still copied"
    );
}
