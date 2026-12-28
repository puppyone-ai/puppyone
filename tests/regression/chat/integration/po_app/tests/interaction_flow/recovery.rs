//! Cross-component contracts at the rendered conversation boundary.
use super::*;
use crate::features::chat_session::{AgentTheme, UnifiedChatEvent};
use crate::ui::appearance::ActiveAppearance;
use gpui::{Modifiers, ScrollDelta, ScrollWheelEvent, point};
use std::cell::RefCell;
use std::rc::Rc;

fn check_paint(
    cx: &mut TestAppContext,
    request: DurableRun,
    selector: &'static str,
    action: &'static str,
) {
    let (chat, cx) = setup(cx, Some(request));
    let bounds = cx.debug_bounds(selector).unwrap();
    let painted = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let surface: gpui::Background = AgentTheme::new(&cx.palette()).blocking_surface.into();
            let center = bounds.center().scale(window.scale_factor());
            window.painted_quads().iter().any(|q| {
                q.background == surface
                    && q.bounds.contains(&center)
                    && q.content_mask.bounds.contains(&center)
            })
        })
    };
    assert!(
        painted(cx),
        "layout alone does not mean the card was painted"
    );
    click(cx, action);
    assert!(cx.debug_bounds(selector).is_none());
    assert!(!painted(cx), "a stale card surface is still painted");
    assert!(chat.ctrl.snapshot().running());
}

#[gpui::test]
fn the_permission_surface_really_leaves_the_painted_scene(cx: &mut TestAppContext) {
    check_paint(cx, permissions(1), "agent-approval-dock", ALLOW);
}
#[gpui::test]
fn the_question_surface_really_leaves_the_painted_scene(cx: &mut TestAppContext) {
    check_paint(cx, questions(1), "agent-question-dock", SKIP);
}

#[gpui::test]
fn scrolling_the_expanded_command_keeps_both_decisions_visible(cx: &mut TestAppContext) {
    let mut run = permissions(2);
    run.tools[0].name = "bash".into();
    run.tools[0].input = json!({"command":"inspect\n".repeat(60)});
    let (chat, cx) = setup(cx, Some(run));
    let collapsed = cx.debug_bounds("agent-approval-dock").unwrap();
    assert!(collapsed.contains(&cx.debug_bounds(ALLOW).unwrap().center()));
    assert!(cx.debug_bounds("agent-approval-content").is_none());
    click(cx, "agent-approval-toggle");
    let card = cx.debug_bounds("agent-approval-dock").unwrap();
    assert!(card.size.height > collapsed.size.height);
    let before = cx.debug_bounds(ALLOW).unwrap();
    assert!(card.contains(&before.center()));
    let viewport = cx.debug_bounds("agent-approval-content").unwrap();
    assert!(viewport.bottom() <= before.top());
    cx.simulate_event(ScrollWheelEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(cx.debug_bounds(ALLOW).unwrap(), before);
    assert!(card.contains(&cx.debug_bounds(DENY).unwrap().center()));
    click(cx, ALLOW);
    assert!(cx.debug_bounds("agent-approval-content").is_none());
    let next = cx.debug_bounds("agent-approval-dock").unwrap();
    assert!(next.contains(&cx.debug_bounds(DENY).unwrap().center()));
    click(cx, DENY);
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 2);
}

#[gpui::test]
fn reviewing_out_of_order_only_resolves_the_visible_request(cx: &mut TestAppContext) {
    let mut run = permissions(3);
    run.tools[0].input = json!({"command":"first\n".repeat(40)});
    run.tools[1].input = json!({"command":"second\n".repeat(30)});
    let (chat, cx) = setup(cx, Some(run));
    cx.simulate_input("draft");
    draw(cx);
    click(cx, "agent-approval-toggle");
    click(cx, "agent-approval-next");
    assert!(cx.debug_bounds("agent-approval-content").is_none());
    assert!(cx.debug_bounds("agent-approval-status:2 / 3").is_some());
    click(cx, "agent-approval-previous");
    assert!(cx.debug_bounds("agent-approval-status:1 / 3").is_some());
    click(cx, "agent-approval-next");
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    click(cx, DENY);
    assert!(matches!(&chat.machine.controls.lock().unwrap()[0].1,
        SessionControlAction::ResolveApproval {call_id,allow:false,..} if call_id=="call-1"));
    assert!(cx.debug_bounds("agent-approval-status:1 / 2").is_some());
    click(cx, ALLOW);
    assert!(matches!(&chat.machine.controls.lock().unwrap()[1].1,
        SessionControlAction::ResolveApproval {call_id,allow:true,..} if call_id=="call-0"));
    assert!(cx.debug_bounds("agent-approval-next").is_none());
    assert_eq!(chat.text(cx), "draft");
}

#[gpui::test]
fn resolving_one_of_two_dock_types_never_dispatches_the_other_action(cx: &mut TestAppContext) {
    let mut run = permissions(1);
    run.questions = questions(1).questions;
    let (chat, cx) = setup(cx, Some(run));
    let release = chat.machine.delay(cx);
    click(cx, ALLOW);
    click(cx, SKIP);
    release.send(()).unwrap();
    chat.until(cx, |cx| {
        cx.debug_bounds(ALLOW).is_none() && !chat.ctrl.snapshot().resolving
    });
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 1);
    assert!(cx.debug_bounds(SKIP).is_some());
    click(cx, SKIP);
    assert!(cx.debug_bounds(SKIP).is_none());
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 2);
}

#[gpui::test]
fn an_ownership_change_removes_all_writing_controls_and_retains_the_personal_draft(
    cx: &mut TestAppContext,
) {
    let mut run = permissions(1);
    run.sender_id = Some("me".into());
    run.questions = questions(1).questions;
    let (chat, cx) = setup_on(cx, MachineCapabilities::cloud_computer(vec![]), Some(run));
    cx.simulate_input("private draft");
    assert!(cx.debug_bounds(ALLOW).is_some() && cx.debug_bounds(SKIP).is_some());
    chat.machine
        .push(|run| run.sender_id = Some("other".into()));
    draw(cx);
    assert!(cx.debug_bounds("hosted-readonly-dock").is_some());
    for selector in [
        ALLOW,
        SKIP,
        ACTION,
        "agent-composer-input",
        "agent-template-attach",
    ] {
        assert!(cx.debug_bounds(selector).is_none(), "{selector}");
    }
    cx.simulate_keystrokes("enter secondary-enter");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    chat.machine.push(|run| run.sender_id = Some("me".into()));
    draw(cx);
    assert_eq!(chat.text(cx), "private draft");
    assert!(cx.debug_bounds(ALLOW).is_some() && cx.debug_bounds(SKIP).is_some());
}

#[gpui::test]
fn stale_interactions_stay_hidden_on_all_terminal_updates(cx: &mut TestAppContext) {
    init(cx);
    for state in [
        DurableRunState::Stopped,
        DurableRunState::Succeeded,
        DurableRunState::Failed,
        DurableRunState::Conflict,
        DurableRunState::OutcomeUnknown,
    ] {
        let mut run = permissions(1);
        run.questions = questions(1).questions;
        let (chat, cx) = mount(
            cx,
            MachineCapabilities::local(vec![], false, true),
            Some(run),
        );
        cx.simulate_input("next");
        assert!(cx.debug_bounds(SKIP).is_some() && cx.debug_bounds(ALLOW).is_some());
        chat.machine.push(|r| r.state = state);
        draw(cx);
        for selector in [
            ALLOW,
            SKIP,
            LIVE,
            "agent-question:submitting",
            "agent-approval-status:Submitting…",
        ] {
            assert!(cx.debug_bounds(selector).is_none(), "{state:?}: {selector}");
        }
        let mut stale = permissions(1);
        stale.sequence = 99;
        chat.machine.runs.track(&stale);
        if let Some(wake) = chat.machine.wake.lock().unwrap().as_ref() {
            wake();
        }
        draw(cx);
        assert!(!chat.ctrl.snapshot().running());
        assert!(cx.debug_bounds(ALLOW).is_none());
        assert_eq!(chat.text(cx), "next");
        assert!(chat.machine.controls.lock().unwrap().is_empty());
        chat.ctrl.close();
    }
}

#[gpui::test]
fn a_later_failure_must_not_reuse_open_diagnostics(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(running()));
    let fail = |code: &str| {
        chat.machine.push(|run| {
            run.state = DurableRunState::Failed;
            run.error_code = Some(code.to_owned());
            run.error_message = Some(format!("failed {code}"));
        })
    };
    let toggle = "turn-failure-diagnostics";
    fail("first");
    draw(cx);
    click(cx, toggle);
    let diagnostic = |code: &str| -> &'static str {
        Box::leak(
            format!(
                "agent-diagnostic:{}: {code}",
                crate::localization::t("agent.header.diagnostics")
            )
            .into_boxed_str(),
        )
    };
    assert!(cx.debug_bounds(diagnostic("first")).is_some());
    click(cx, "agent-composer-input");
    cx.simulate_input("next");
    click(cx, ACTION);
    assert!(cx.debug_bounds(toggle).is_none());
    fail("second");
    draw(cx);
    assert!(cx.debug_bounds(toggle).is_some());
    assert!(
        cx.debug_bounds("agent-status-detail:failed second")
            .is_some()
    );
    assert!(cx.debug_bounds(diagnostic("second")).is_none());
    click(cx, toggle);
    assert!(cx.debug_bounds(diagnostic("second")).is_some());
    assert!(cx.debug_bounds(diagnostic("first")).is_none());
}

#[gpui::test]
fn dismissing_a_refusal_keeps_the_recovered_payload_and_never_executes_it(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("check");
    paste(cx);
    chat.machine.refuse_once();
    click(cx, ACTION);
    assert!(cx.debug_bounds(ERROR).is_some());
    click(cx, "agent-error-dismiss");
    assert!(cx.debug_bounds(ERROR).is_none());
    assert!(cx.debug_bounds(IMAGE).is_some());
    assert_eq!(chat.text(cx), "check");
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
    click(cx, ACTION);
    let sent = chat.machine.turns.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].parts, sent[1].parts);
}

#[gpui::test]
fn a_submit_refusal_never_replaces_the_draft_on_a_new_machine(cx: &mut TestAppContext) {
    switch_during_submit(cx, true);
}

#[gpui::test]
fn a_submit_receipt_never_binds_the_previous_session_to_a_new_machine(cx: &mut TestAppContext) {
    switch_during_submit(cx, false);
}

fn switch_during_submit(cx: &mut TestAppContext, refused: bool) {
    let (chat, cx) = setup(cx, None);
    if refused {
        chat.machine.refuse_once();
    }
    let release = chat.machine.delay(cx);
    cx.simulate_input("previous machine");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(chat.ctrl.snapshot().submitting);
    let next = Machine::new(MachineCapabilities::remote_computer(vec![]), None);
    chat.ctrl.switch_port(next.clone());
    draw(cx);
    let submitting = chat.ctrl.snapshot().submitting;
    cx.simulate_input("new machine");
    let before = next.reads.load(Ordering::SeqCst);
    release.send(()).unwrap();
    chat.until(cx, |_| next.reads.load(Ordering::SeqCst) > before);
    assert!(cx.debug_bounds(ERROR).is_none());
    assert_eq!(chat.text(cx), "new machine");
    assert!(next.turns.lock().unwrap().is_empty());
    assert!(chat.ctrl.snapshot().session_id.is_none());
    assert!(!submitting, "a new machine is not submitting");
}

#[gpui::test]
fn markdown_actions_reach_the_conversation_without_copy_or_draft_side_effects(
    cx: &mut TestAppContext,
) {
    let mut run = running();
    run.state = DurableRunState::Succeeded;
    run.assistant_text = "[Notes](src/notes.md) · [Website](https://example.org/demo)".into();
    let (chat, cx) = setup(cx, Some(run));
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    chat.panel.update(cx, |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, e: &UnifiedChatEvent, _| match e {
            UnifiedChatEvent::OpenFile(path) => log.borrow_mut().push(("file", path.clone())),
            UnifiedChatEvent::OpenUrl(url) => log.borrow_mut().push(("url", url.clone())),
            _ => {}
        })
        .detach();
    });
    cx.simulate_input("notes");
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into())));
    click(cx, "agent-markdown-chip:Notes");
    click(cx, "agent-markdown-chip:Website");
    assert_eq!(
        *events.borrow(),
        [
            ("file", "src/notes.md".to_string()),
            ("url", "https://example.org/demo".to_string())
        ]
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|v| v.text()).as_deref(),
        Some("unchanged")
    );
    assert_eq!(chat.text(cx), "notes");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
}

#[gpui::test]
fn toggling_svg_source_and_copying_keeps_the_chat_and_raw_source_intact(cx: &mut TestAppContext) {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="8"/></svg>"#;
    let mut run = running();
    run.state = DurableRunState::Succeeded;
    run.assistant_text = format!("```svg\n{svg}\n```");
    let (chat, cx) = setup(cx, Some(run));
    cx.simulate_input("keep me");
    for i in 0..6 {
        let toggle = cx.debug_bounds("agent-artifact-toggle-source:svg").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::none());
        draw(cx);
        assert_eq!(
            cx.debug_bounds("agent-markdown-svg-preview").is_some(),
            i % 2 == 1
        );
        click(cx, "agent-artifact-copy");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(svg)
        );
    }
    assert_eq!(chat.text(cx), "keep me");
    assert!(chat.machine.controls.lock().unwrap().is_empty());
}
