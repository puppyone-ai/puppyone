//! Sequences that cross editor, popover, run, and pane boundaries.
use super::*;
use crate::agent::contract::session_port::ProviderModelInfo;
use crate::features::ui_templates::{afterglow_skin, official, studio_skin};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*};

#[gpui::test]
fn the_empty_stream_placeholder_does_not_hide_thinking_before_first_text(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(running()));
    assert!(
        cx.debug_bounds(INITIAL_TURN_HEADER).is_some(),
        "no feedback before first output"
    );
    chat.machine.push(|run| run.assistant_text = "  \n".into());
    draw(cx);
    assert!(cx.debug_bounds(INITIAL_TURN_HEADER).is_some());
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
    chat.machine
        .push(|run| run.assistant_text = "开始\n\n".into());
    draw(cx);
    assert!(cx.debug_bounds(LIVE).is_none());
    assert_eq!(shown_turns(&chat.ctrl)[0].answer, "开始\n\n");
    // The provider delta precedes the first visible paragraph by one native
    // stream frame. Until that commit, the empty body has no footer.
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(16));
    draw(cx);
    let dots = cx
        .debug_bounds("agent-reply-dots")
        .expect("visible output owns the dots");
    assert!(dots.size.width > px(0.) && dots.size.height > px(0.));
    chat.ctrl.set_quiet_for(std::time::Duration::from_secs(121));
    draw(cx);
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_none());
    assert!(chat.ctrl.snapshot().running(), "text never completes a run");
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    draw(cx);
    assert!(cx.debug_bounds(LIVE).is_none());
    assert!(cx.debug_bounds(INITIAL_TURN_HEADER).is_none());
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
    assert!(!chat.ctrl.snapshot().running());
}

#[gpui::test]
fn reply_footer_workbench_and_timeout_follow_the_same_turn(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(running()));
    let badge = |cx: &mut VisualTestContext| {
        chat.panel
            .read_with(cx, |p, _| p.presentation().unwrap().running)
    };
    let quiet = |cx: &mut VisualTestContext| {
        chat.ctrl.set_quiet_for(Duration::from_secs(121));
        chat.panel.update(cx, |_, cx| cx.notify());
        draw(cx);
    };
    quiet(cx);
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_some());
    let late = chat
        .machine
        .push(|run| run.assistant_text = "First paragraph.\n\n".into());
    quiet(cx);
    assert!(badge(cx));
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_none());
    cx.executor().advance_clock(Duration::from_millis(16));
    draw(cx);
    assert!(cx.debug_bounds("agent-reply-dots").is_some());
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_none());
    chat.machine.push(|run| {
        run.tools.push(DurableToolCall {
            call_id: "check".into(),
            name: "bash".into(),
            state: "executing".into(),
            text_offset: Some(run.assistant_text.len() as u64),
            ..Default::default()
        })
    });
    quiet(cx);
    assert!(badge(cx));
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
    assert!(cx.debug_bounds("agent-tool-active").is_some());
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_none());
    chat.machine.push(|run| {
        run.tools[0].state = "completed".into();
        run.assistant_text.push_str("Final answer.\n\n");
    });
    quiet(cx);
    cx.executor().advance_clock(Duration::from_millis(16));
    draw(cx);
    assert!(cx.debug_bounds("agent-reply-dots").is_some());
    assert!(cx.debug_bounds("agent-tool-active").is_none());
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    quiet(cx);
    assert!(!badge(cx));
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
    assert!(cx.debug_bounds("agent-turn-wait:unresponsive").is_none());
    chat.machine.runs.track(&late);
    quiet(cx);
    assert!(!chat.ctrl.snapshot().running() && !badge(cx));
    assert!(cx.debug_bounds("agent-reply-dots").is_none());
}

#[gpui::test]
fn no_late_success_can_clear_an_unrelated_new_draft(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(permissions(1)));
    let release = chat.machine.delay(cx);
    click(cx, ALLOW);
    assert!(
        cx.debug_bounds("agent-approval-status:Submitting…")
            .is_some()
    );
    click(cx, "agent-composer-input");
    cx.simulate_input("下一条");
    release.send(()).unwrap();
    chat.until(cx, |cx| {
        cx.debug_bounds(ALLOW).is_none() && !chat.ctrl.snapshot().resolving
    });
    cx.simulate_input("!");
    assert_eq!(chat.text(cx), "下一条!");
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 1);
}

#[gpui::test]
fn a_late_refusal_after_another_client_answered_cannot_poison_the_next_card(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, Some(permissions(2)));
    chat.machine.refuse_once();
    let release = chat.machine.delay(cx);
    click(cx, ALLOW);
    chat.machine
        .push(|run| run.tools[0].state = "approved".into());
    draw(cx);
    assert!(cx.debug_bounds(ALLOW).is_some());
    assert!(
        cx.debug_bounds("agent-approval-status:Submitting…")
            .is_none(),
        "second request is not submitting"
    );
    chat.release_and_follow(cx, release);
    assert!(!chat.ctrl.snapshot().resolving);
    assert!(cx.debug_bounds(ERROR).is_none());
    click(cx, DENY);
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 2);
}

#[gpui::test]
fn completion_while_stop_is_in_flight_restores_the_prompt_even_if_stop_is_refused(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, Some(running()));
    chat.machine.refuse_once();
    let release = chat.machine.delay(cx);
    cx.simulate_input("follow up");
    click(cx, ACTION);
    chat.machine.push(|r| {
        r.state = DurableRunState::Succeeded;
        r.assistant_text = "all done".into()
    });
    draw(cx);
    assert!(!chat.ctrl.snapshot().running());
    assert!(
        !chat.ctrl.snapshot().stopping,
        "completed but Stop is still busy"
    );
    chat.release_and_follow(cx, release);
    assert!(!chat.ctrl.snapshot().stopping);
    assert!(cx.debug_bounds(ERROR).is_none());
    click(cx, ACTION);
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
}

#[gpui::test]
fn recovery_does_not_merge_old_text_into_a_new_image_only_draft(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("old instruction");
    chat.machine.refuse_once();
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(chat.ctrl.snapshot().submitting);
    // A file chooser opened before Send may complete while the inline
    // pick/paste controls are disabled. Deliver its result at that boundary.
    drop(
        chat.ctrl
            .add_files(vec![crate::agent::contract::protocol::StageFile {
                name: "pasted-image-1.png".into(),
                mime: "image/png".into(),
                size: 3.,
                bytes: Some(Arc::new(vec![2, 3, 4])),
                ..Default::default()
            }]),
    );
    draw(cx);
    assert!(cx.debug_bounds(IMAGE).is_some());
    release.send(()).unwrap();
    chat.until(cx, |cx| cx.debug_bounds(ERROR).is_some());
    assert_eq!(chat.text(cx), "");
    assert!(cx.debug_bounds(IMAGE).is_some());
    click(cx, ACTION);
    assert!(matches!(
        chat.machine.turns.lock().unwrap()[1].parts.as_slice(),
        [InputPart::Attachment(_)]
    ));
}

#[gpui::test]
fn a_refused_plain_message_can_be_edited_and_sent_again_once(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    chat.machine.refuse_once();
    cx.simulate_input("try");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(chat.text(cx), "try");
    assert!(cx.debug_bounds(ERROR).is_some());
    cx.simulate_input(" again");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds(ERROR).is_none());
    let sent = chat.machine.turns.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].prompt_text(), "try again");
}

#[gpui::test]
fn changing_appearance_preserves_mixed_draft_selection_during_streaming(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(running()));
    cx.simulate_input("A猫Z");
    cx.simulate_keystrokes("left shift-left");
    for (index, skin) in [studio_skin(), afterglow_skin(), official()]
        .into_iter()
        .enumerate()
    {
        chat.machine
            .push(|run| run.assistant_text.push_str("one paragraph\n\n"));
        chat.panel.update(cx, |p, cx| p.apply_skin(skin, cx));
        cx.simulate_resize(size(px([360., 1100., 520.][index]), px(640.)));
        draw(cx);
        assert_eq!(chat.text(cx), "A猫Z");
    }
    cx.simulate_input("🚲");
    assert_eq!(chat.text(cx), "A🚲Z");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(chat.text(cx), "A猫Z");
    cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(chat.text(cx), "A🚲Z");
}

fn geometry(
    cx: &mut TestAppContext,
    skin: Arc<crate::features::ui_templates::Skin>,
    question: bool,
) {
    let (chat, cx) = setup(
        cx,
        Some(if question {
            questions(1)
        } else {
            permissions(1)
        }),
    );
    chat.panel.update(cx, |p, cx| p.apply_skin(skin, cx));
    cx.simulate_input("草稿");
    let target = if question { SKIP } else { ALLOW };
    for width in [360., 480., 1024., 360.] {
        cx.simulate_resize(size(px(width), px(680.)));
        draw(cx);
        let input = cx.debug_bounds("agent-composer-input").unwrap();
        let card_action = cx.debug_bounds(target).unwrap();
        let send = cx.debug_bounds(ACTION).unwrap();
        for bounds in [input, card_action, send] {
            assert!(
                bounds.left() >= px(0.)
                    && bounds.right() <= px(width)
                    && bounds.top() >= px(0.)
                    && bounds.bottom() <= px(680.),
                "{width}: {bounds:?}"
            );
            assert!(bounds.size.width > px(8.) && bounds.size.height > px(8.));
        }
        assert!(
            card_action.bottom() <= input.top(),
            "{width}: {card_action:?} vs {input:?}"
        );
    }
    click(cx, target);
    assert!(cx.debug_bounds(target).is_none(), "real hit test");
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 1);
    assert_eq!(chat.text(cx), "草稿");
}

#[gpui::test]
fn official_permission_actions_fit_and_are_clickable_after_resize(cx: &mut TestAppContext) {
    geometry(cx, official(), false);
}
#[gpui::test]
fn studio_question_actions_fit_and_are_clickable_after_resize(cx: &mut TestAppContext) {
    geometry(cx, studio_skin(), true);
}
#[gpui::test]
fn afterglow_permission_actions_fit_and_are_clickable_after_resize(cx: &mut TestAppContext) {
    geometry(cx, afterglow_skin(), false);
}

pub(super) fn models() -> MachineCapabilities {
    let provider = ProviderCapability {
        id: "codex".into(),
        display_name: "Codex".into(),
        model_infos: ["Alpha", "Beta"]
            .into_iter()
            .map(|label| ProviderModelInfo {
                id: label.to_lowercase(),
                display_name: Some(label.into()),
                reasoning_efforts: vec!["low".into(), "high".into()],
                default_reasoning_effort: Some("low".into()),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    MachineCapabilities::local(
        vec![
            provider,
            ProviderCapability {
                id: "other".into(),
                display_name: "Other".into(),
                ..Default::default()
            },
        ],
        false,
        true,
    )
}

#[gpui::test]
fn first_send_moves_the_live_picker_below_the_reply_field(cx: &mut TestAppContext) {
    let (chat, cx) = setup_on(cx, models(), None);
    let picker = "agent-unified-picker:Alpha";
    let card = "agent-composer-card";
    let before = cx.debug_bounds(card).unwrap();
    assert!(cx.debug_bounds(picker).unwrap().bottom() <= before.bottom());
    let dock = cx.debug_bounds("agent-dock").unwrap();
    assert_eq!(dock.bottom() - before.bottom(), px(20.));
    cx.simulate_input("Start");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let after = cx.debug_bounds(card).unwrap();
    assert!(after.size.height < before.size.height);
    let footer = cx.debug_bounds(picker).unwrap();
    assert!(footer.top() > after.bottom());
    let dock = cx.debug_bounds("agent-dock").unwrap();
    assert_eq!(dock.bottom() - footer.bottom(), px(8.));
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    draw(cx);
    cx.simulate_input("继续");
    click(cx, picker);
    click(cx, "agent-unified-model-1");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("agent-unified-picker:Beta").unwrap().top() > after.bottom());
    assert_eq!(chat.text(cx), "继续");
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
}

#[gpui::test]
fn permission_picker_moves_to_the_reply_footer_and_changes_only_future_submits(
    cx: &mut TestAppContext,
) {
    use crate::agent::contract::session_port::permission;
    let mut provider = models().providers.remove(0);
    provider.modes = vec![
        permission::DEFAULT.into(),
        permission::UNTRUSTED.into(),
        permission::NEVER.into(),
    ];
    let (chat, cx) = setup_on(
        cx,
        MachineCapabilities::remote_computer(vec![provider]),
        None,
    );
    cx.simulate_input("First");
    click(cx, "agent-permission");
    assert!(cx.debug_bounds("agent-unified-model-0").is_none());
    click(cx, "agent-permission-1");
    assert_eq!(chat.text(cx), "First");
    assert!(cx.debug_bounds("agent-permission-1").is_none());
    click(cx, ACTION);
    let card = cx.debug_bounds("agent-composer-card").unwrap();
    let footer = cx.debug_bounds("agent-permission").unwrap();
    let picker = cx.debug_bounds("agent-unified-picker:Alpha").unwrap();
    assert!(footer.top() > card.bottom() && footer.right() <= picker.left());
    click(cx, "agent-permission");
    click(cx, "agent-permission-2");
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    assert!(chat.ctrl.snapshot().running());
    assert_eq!(
        chat.machine.turns.lock().unwrap()[0].mode_id.as_deref(),
        Some(permission::UNTRUSTED)
    );
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    draw(cx);
    chat.ctrl.set_draft("Second".into());
    draw(cx);
    click(cx, ACTION);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].mode_id.as_deref(), Some(permission::NEVER));
    assert_eq!(turns[1].provider_id, turns[0].provider_id);
    assert_eq!(turns[1].session_id.as_deref(), Some("chat"));
    drop(turns);
    chat.machine
        .push(|run| run.state = DurableRunState::Succeeded);
    draw(cx);
    click(cx, "agent-permission");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("agent-permission-0").is_none());
    assert_eq!(
        chat.ctrl.snapshot().selected_mode_id.as_deref(),
        Some(permission::NEVER)
    );
    click(cx, "agent-permission");
    click(cx, "agent-permission-0");
    chat.ctrl.set_draft("Third".into());
    draw(cx);
    click(cx, ACTION);
    assert_eq!(
        chat.machine.turns.lock().unwrap()[2].mode_id.as_deref(),
        Some(permission::DEFAULT)
    );
}

#[gpui::test]
fn permission_picker_never_resolves_an_outstanding_approval(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::permission;
    let mut caps = models();
    caps.providers[0].modes = vec!["agent".into(), permission::ACCEPT_EDITS.into()];
    let mut pending = permissions(1);
    pending.provider_id = Some(caps.providers[0].id.clone());
    let (chat, cx) = setup_on(cx, caps, Some(pending));
    assert!(cx.debug_bounds(ALLOW).is_some());
    chat.ctrl.set_turn_mode(permission::ACCEPT_EDITS.into());
    draw(cx);
    assert!(chat.ctrl.snapshot().waiting_approval());
    assert!(cx.debug_bounds(ALLOW).is_some());
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    assert!(chat.machine.turns.lock().unwrap().is_empty());
}

#[gpui::test]
fn permission_picker_refuses_a_withdrawn_policy_without_consuming_the_draft(
    cx: &mut TestAppContext,
) {
    use crate::agent::contract::session_port::permission;
    let (chat, cx) = setup_on(cx, models(), None);
    chat.ctrl.set_turn_mode(permission::ACCEPT_EDITS.into());
    chat.ctrl.set_draft("Keep this".into());
    assert!(chat.ctrl.submit_draft().is_err());
    draw(cx);
    assert_eq!(chat.text(cx), "Keep this");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert!(chat.ctrl.snapshot().selected_mode_id.is_none());
    click(cx, ACTION);
    assert_eq!(chat.machine.turns.lock().unwrap()[0].mode_id, None);
}

#[gpui::test]
fn permission_picker_launcher_handoff_applies_before_the_first_submit(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::permission;
    use crate::features::chat_session::computers::LauncherSubmission;
    let mut caps = models();
    caps.providers[0].modes = vec![permission::DEFAULT.into(), permission::ON_REQUEST.into()];
    let (chat, cx) = setup_on(cx, caps, None);
    let mut submission = LauncherSubmission::plain("First");
    submission.mode = Some(permission::ON_REQUEST.into());
    chat.panel.update_in(cx, |panel, window, cx| {
        panel.set_launcher_submission(submission, window, cx);
    });
    draw(cx);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].mode_id.as_deref(), Some(permission::ON_REQUEST));
    assert!(chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn permission_picker_is_absent_without_a_real_choice(cx: &mut TestAppContext) {
    let mut caps = models();
    caps.providers[0].modes = vec!["agent".into()];
    let (_, cx) = setup_on(cx, caps, None);
    assert!(cx.debug_bounds("agent-permission").is_none());
    assert!(cx.debug_bounds("agent-unified-picker:Alpha").is_some());
}

#[gpui::test]
fn choosing_a_model_and_effort_changes_the_actual_next_turn(cx: &mut TestAppContext) {
    check_model_and_effort(cx, models());
}

#[gpui::test]
fn a_single_remote_agent_still_allows_model_and_effort_selection(cx: &mut TestAppContext) {
    let provider = models().providers.remove(0);
    check_model_and_effort(cx, MachineCapabilities::remote_computer(vec![provider]));
}

fn check_model_and_effort(cx: &mut TestAppContext, caps: MachineCapabilities) {
    let (chat, cx) = setup_on(cx, caps, None);
    cx.simulate_input("check");
    click(cx, "agent-unified-picker:Alpha");
    click(cx, "agent-unified-model-1");
    assert!(cx.debug_bounds("agent-unified-picker:Beta").is_some());
    click(cx, "agent-unified-effort-1");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("agent-unified-model-0").is_none());
    assert_eq!(chat.text(cx), "check");
    click(cx, ACTION);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].model_id.as_deref(), Some("beta"));
    assert_eq!(turns[0].effort.as_deref(), Some("high"));
    assert_eq!(turns[0].provider_id.as_deref(), Some("codex"));
}

#[gpui::test]
fn clicking_the_editor_dismisses_the_model_menu_without_sending(cx: &mut TestAppContext) {
    let (chat, cx) = setup_on(cx, models(), None);
    click(cx, "agent-unified-picker:Alpha");
    assert!(cx.debug_bounds("agent-unified-model-1").is_some());
    // The trailing menu overlaps the right-hand portion of the editor.
    let editor = cx.debug_bounds("agent-composer-input").unwrap();
    let at = gpui::point(editor.left() + px(10.), editor.center().y);
    assert!(at.x < cx.debug_bounds("agent-unified-model-1").unwrap().left());
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-unified-model-1").is_none());
    cx.simulate_input("draft");
    assert_eq!(chat.text(cx), "draft");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
}

struct Pair([Entity<UnifiedChatConversation>; 2]);
impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().children(
            self.0
                .iter()
                .map(|view| div().h_full().flex_1().min_w_0().child(view.clone())),
        )
    }
}

fn split(cx: &mut TestAppContext) -> ([Chat; 2], &mut VisualTestContext) {
    init(cx);
    let mut chats = vec![];
    let (_, cx) = cx.add_window_view(|w, cx| {
        for (caps, mut run) in [
            (
                MachineCapabilities::local(vec![], false, true),
                permissions(1),
            ),
            (MachineCapabilities::remote_computer(vec![]), questions(1)),
        ] {
            run.session_id = format!("session-{}", chats.len());
            let sid = run.session_id.clone();
            let machine = Machine::new(caps, Some(run));
            let (wake, rx) = Wake::channel();
            let ctrl = UnifiedSessionController::new(machine.clone(), Some(sid), None, wake);
            let panel = cx.new(|cx| UnifiedChatConversation::new(ctrl.clone(), rx, None, w, cx));
            panel.update(cx, |v, cx| v.set_presentation(true, true, w, cx));
            chats.push(Chat {
                machine,
                ctrl,
                panel,
            });
        }
        Pair([chats[0].panel.clone(), chats[1].panel.clone()])
    });
    cx.simulate_resize(size(px(1080.), px(840.)));
    draw(cx);
    ([chats.remove(0), chats.remove(0)], cx)
}

#[gpui::test]
fn sibling_push_and_dock_dismissal_preserve_the_active_editor_selection(cx: &mut TestAppContext) {
    let ([left, right], cx) = split(cx);
    right
        .panel
        .update_in(cx, |v, w, cx| v.focus_composer(w, cx));
    cx.simulate_input("draft");
    cx.simulate_keystrokes("shift-left shift-left");
    assert!(cx.debug_bounds(ALLOW).is_some() && cx.debug_bounds(SKIP).is_some());
    left.machine.push(|run| {
        run.tools.clear();
        run.state = DurableRunState::Running;
    });
    draw(cx);
    assert!(cx.debug_bounds(ALLOW).is_none() && cx.debug_bounds(SKIP).is_some());
    cx.simulate_input("gon");
    assert_eq!(right.text(cx), "dragon");
    assert_eq!(left.text(cx), "");
    assert!(left.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn two_panes_with_the_same_run_id_keep_drafts_pastes_and_decisions_separate(
    cx: &mut TestAppContext,
) {
    let ([left, right], cx) = split(cx);
    for i in 0..6 {
        for (chat, token) in [(&left, "L"), (&right, "R")] {
            chat.panel.update_in(cx, |p, w, cx| p.focus_composer(w, cx));
            cx.simulate_input(token);
            draw(cx);
            assert_eq!(chat.text(cx), token.repeat(i + 1));
        }
    }
    paste(cx);
    assert_eq!(left.ctrl.inline_image_count(), 0);
    assert_eq!(right.ctrl.inline_image_count(), 1);
    click(cx, DENY);
    assert!(cx.debug_bounds(SKIP).is_some());
    assert!(right.machine.controls.lock().unwrap().is_empty());
    click(cx, SKIP);
    assert!(matches!(
        left.machine.controls.lock().unwrap()[0].1,
        SessionControlAction::ResolveApproval { allow: false, .. }
    ));
    assert!(matches!(
        right.machine.controls.lock().unwrap()[0].1,
        SessionControlAction::ResolveQuestion { rejected: true, .. }
    ));
    assert_eq!(left.text(cx), "LLLLLL");
    assert_eq!(right.text(cx), "RRRRRR");
}

#[gpui::test]
fn ten_turns_alternate_stop_and_completion_without_duplicate_or_stale_state(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, None);
    for i in 0..10 {
        let text = format!("turn {i} 🐶");
        click(cx, "agent-composer-input");
        cx.simulate_input(&text);
        cx.simulate_keystrokes("enter enter");
        draw(cx);
        chat.machine
            .push(|run| run.assistant_text = format!("answer {i}"));
        draw(cx);
        if i % 2 == 0 {
            click(cx, ACTION);
        } else {
            chat.machine
                .push(|run| run.state = DurableRunState::Succeeded);
            draw(cx);
        }
        assert!(cx.debug_bounds(LIVE).is_none());
        assert_eq!(chat.text(cx), "");
        let shown = shown_turns(&chat.ctrl);
        assert_eq!(shown.len(), i + 1);
        assert_eq!(shown[i].answer, format!("answer {i}"));
        assert_eq!(chat.machine.turns.lock().unwrap()[i].prompt_text(), text);
    }
    assert_eq!(chat.machine.controls.lock().unwrap().len(), 5);
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 10);
}
