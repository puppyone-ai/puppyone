//! The real conversation, its native editors, and a push-driven machine. A
//! receipt can be held independently of display updates (including other clients).
use super::pane_actions::{click, draw};
use super::*;
use crate::agent::contract::session_port::{
    DisplayRead, DurableRun, RunSessions, SessionControlAction, SessionStatus, SessionSummary,
    SubmitTurn,
};
use crate::features::chat_session::session::WorkspaceEntry;
use gpui::{ClipboardItem, Entity, VisualTestContext, px, size};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

#[path = "interaction_flow/close_dialog.rs"]
mod close_dialog;
#[path = "interaction_flow/combined.rs"]
mod combined;
#[path = "interaction_flow/recovery.rs"]
mod recovery;
#[path = "interaction_flow/send_stability.rs"]
mod send_stability;
#[path = "interaction_flow/transitions.rs"]
mod transitions;

const ACTION: &str = "agent-composer-action";
const ALLOW: &str = "agent-approval:accept";
const DENY: &str = "agent-approval:decline";
const CONTINUE: &str = "agent-question:continue";
const SKIP: &str = "agent-question:skip";
const OTHER: &str = "agent-question:input:0";
const IMAGE: &str = "agent-attachment-remove:pasted-image-1.png";
const ERROR: &str = "agent-status:Not accepted";
const LIVE: &str = "agent-row:live-tail";
// The running status belongs to its turn. The separate tail can disappear
// when a header already shows progress.
const INITIAL_TURN_HEADER: &str = "agent-row:row:turn-live:run-1";
const SENT_TURN_HEADER: &str = "agent-row:row:turn-live:sent-1";

fn running() -> DurableRun {
    DurableRun {
        id: "run-1".into(),
        session_id: "chat".into(),
        prompt: "Inspect".into(),
        sequence: 1,
        state: DurableRunState::Running,
        ..Default::default()
    }
}

fn permissions(count: usize) -> DurableRun {
    let mut run = running();
    run.state = DurableRunState::WaitingApproval;
    for index in 0..count {
        run.tools.push(DurableToolCall {
            call_id: format!("call-{index}"),
            name: "write".into(),
            state: "waiting".into(),
            input: json!({"path":format!("report-{index}.md")}),
            ..Default::default()
        });
    }
    run
}

fn questions(count: usize) -> DurableRun {
    let mut run = running();
    for index in 0..count {
        run.questions.push(serde_json::from_value(json!({
            "requestId": format!("ask-{index}"),
            "questions":[{"question":"Which?", "custom":true,"options":[{"label":"A"},{"label":"B"}]}]
        })).unwrap());
    }
    run
}

struct Machine {
    caps: MachineCapabilities,
    runs: RunSessions,
    reads: AtomicUsize,
    current: Mutex<DurableRun>,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    turns: Mutex<Vec<SubmitTurn>>,
    computer: Mutex<Vec<crate::agent::contract::session_port::ChatComputer>>,
    controls: Mutex<Vec<(String, SessionControlAction)>>,
    refuse: Mutex<Option<SessionPortError>>,
    hold: Mutex<Option<mpsc::Receiver<()>>>,
}

impl Machine {
    fn new(caps: MachineCapabilities, initial: Option<DurableRun>) -> Arc<Self> {
        let runs = RunSessions::new(None);
        if let Some(run) = &initial {
            runs.track(run);
        }
        Arc::new(Self {
            caps,
            runs,
            reads: AtomicUsize::new(0),
            current: Mutex::new(initial.unwrap_or_default()),
            wake: Mutex::default(),
            turns: Mutex::default(),
            computer: Mutex::default(),
            controls: Mutex::default(),
            refuse: Mutex::default(),
            hold: Mutex::default(),
        })
    }

    fn push(&self, change: impl FnOnce(&mut DurableRun)) -> DurableRun {
        let mut current = self.current.lock().unwrap();
        change(&mut current);
        current.sequence += 1;
        self.runs.track(&current);
        let run = current.clone();
        drop(current);
        if let Some(wake) = self.wake.lock().unwrap().as_ref() {
            wake();
        }
        run
    }

    fn delay(&self, cx: &VisualTestContext) -> mpsc::Sender<()> {
        // Only held receipts run on an OS worker. Keep every synchronous
        // interaction under GPUI's deterministic scheduler.
        cx.executor().allow_parking();
        let (release, wait) = mpsc::channel();
        *self.hold.lock().unwrap() = Some(wait);
        release
    }

    fn refuse_once(&self) {
        *self.refuse.lock().unwrap() = Some(SessionPortError::unavailable("Not accepted"));
    }

    fn receipt(&self) -> Result<(), SessionPortError> {
        let gate = self.hold.lock().unwrap().take();
        if let Some(wait) = gate {
            wait.recv_timeout(Duration::from_secs(5))
                .map_err(|_| SessionPortError::unavailable("No receipt"))?;
        }
        self.refuse.lock().unwrap().take().map_or(Ok(()), Err)
    }
}

impl AgentSessionPort for Machine {
    fn chat_computers(
        &self,
        id: String,
        update: Option<crate::agent::contract::session_port::ChatComputerUpdate>,
    ) -> Result<Vec<crate::agent::contract::session_port::ChatComputer>, SessionPortError> {
        assert_eq!(id, "chat");
        let mut saved = self.computer.lock().unwrap();
        if let Some(update) = update {
            assert_eq!(*saved, update.expected);
            *saved = update.next;
        }
        Ok(saved.clone())
    }
    fn capabilities(&self) -> MachineCapabilities {
        self.caps.clone()
    }
    fn list_sessions(&self, _: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        Ok(vec![])
    }
    fn calls_return_at_once(&self) -> bool {
        self.hold.lock().unwrap().is_none()
    }
    fn subscribe_wake(
        &self,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        *self.wake.lock().unwrap() = Some(wake);
        Some(Box::new(|| {}))
    }
    fn read_display(
        &self,
        session: Option<&str>,
        after: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(self.runs.read_cached_display(session, after))
    }
    fn status(&self, session: Option<&str>) -> SessionStatus {
        let mut status = self.runs.status(session);
        status.runtime_id = self.current.lock().unwrap().provider_id.clone();
        status
    }
    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let index = {
            let mut turns = self.turns.lock().unwrap();
            turns.push(turn.clone());
            turns.len()
        };
        self.receipt()?;
        for intent in turn.computers().filter_map(|c| c.intent.as_ref()) {
            let mut saved = self.computer.lock().unwrap();
            if intent.explicit {
                saved.push(intent.selection.clone());
            } else {
                assert!(saved.contains(&intent.selection));
            }
        }
        if self.caps.supports_queue
            && self.current.lock().unwrap().state == DurableRunState::Running
        {
            let waiting = DurableRun {
                id: format!("sent-{index}"),
                session_id: "chat".into(),
                request_id: turn.request_id.clone(),
                prompt: turn.prompt_text(),
                state: DurableRunState::Queued,
                ..Default::default()
            };
            self.runs.track(&waiting);
            return Ok(waiting);
        }
        Ok(self.push(|run| {
            *run = running();
            run.id = format!("sent-{index}");
            run.prompt = turn.prompt_text();
            run.provider_id = turn.provider_id;
            run.request_id = turn.request_id;
        }))
    }
    fn control(
        &self,
        id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        self.controls
            .lock()
            .unwrap()
            .push((id.into(), action.clone()));
        self.receipt()?;
        if matches!(action, SessionControlAction::SetControls { .. }) {
            return Ok(self.current.lock().unwrap().clone());
        }
        Ok(self.push(|run| match action {
            SessionControlAction::Stop => run.state = DurableRunState::Stopped,
            SessionControlAction::ResolveApproval { call_id, allow, .. } => {
                let tool = run
                    .tools
                    .iter_mut()
                    .find(|t| t.call_id == call_id)
                    .expect("visible call");
                tool.state = if allow { "approved" } else { "rejected" }.into();
                if !run.has_pending_approval() {
                    run.state = DurableRunState::Running;
                }
            }
            SessionControlAction::ResolveQuestion { request_id, .. } => {
                run.questions.retain(|q| q.request_id != request_id)
            }
            other => panic!("unexpected control {other:?}"),
        }))
    }
}

struct Chat {
    machine: Arc<Machine>,
    ctrl: UnifiedSessionController,
    panel: Entity<UnifiedChatConversation>,
}

impl Chat {
    // A push can legitimately unlock a control before the worker returns.
    // Wait for the worker's follow-up read, not just the unlocked button.
    fn release_and_follow(&self, cx: &mut VisualTestContext, release: mpsc::Sender<()>) {
        let reads = self.machine.reads.load(Ordering::SeqCst);
        release.send(()).unwrap();
        self.until(cx, |_| self.machine.reads.load(Ordering::SeqCst) > reads);
    }

    fn text(&self, cx: &mut VisualTestContext) -> String {
        let text = self
            .panel
            .read_with(cx, |v, cx| v.composer.read(cx).document(cx).0);
        assert_eq!(
            text,
            self.ctrl.snapshot().draft,
            "editor and outgoing draft diverged"
        );
        text
    }
    fn until(&self, cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            draw(cx);
            if done(cx) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "did not settle: {:?}",
                self.ctrl.snapshot()
            );
            std::thread::yield_now();
        }
    }
}

fn init(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::form_input::bind_keys(cx);
    });
}

fn setup(cx: &mut TestAppContext, initial: Option<DurableRun>) -> (Chat, &mut VisualTestContext) {
    setup_on(cx, MachineCapabilities::local(vec![], false, true), initial)
}

fn setup_on(
    cx: &mut TestAppContext,
    caps: MachineCapabilities,
    initial: Option<DurableRun>,
) -> (Chat, &mut VisualTestContext) {
    init(cx);
    mount(cx, caps, initial)
}

fn mount(
    cx: &mut TestAppContext,
    caps: MachineCapabilities,
    initial: Option<DurableRun>,
) -> (Chat, &mut VisualTestContext) {
    let sid = initial.as_ref().map(|r| r.session_id.clone());
    let machine = Machine::new(caps, initial);
    let (wake, rx) = Wake::channel();
    let ctrl = UnifiedSessionController::new(machine.clone(), sid, Some("me".into()), wake);
    let (panel, cx) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx)
    });
    cx.simulate_resize(size(px(760.), px(840.)));
    panel.update_in(cx, |v, window, cx| {
        v.set_presentation(true, true, window, cx);
        v.focus_composer(window, cx);
    });
    draw(cx);
    (
        Chat {
            machine,
            ctrl,
            panel,
        },
        cx,
    )
}

fn paste(cx: &mut VisualTestContext) {
    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3, 4]);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
    cx.simulate_keystrokes("secondary-v");
    draw(cx);
    assert!(
        cx.debug_bounds(IMAGE).is_some(),
        "paste should attach an image"
    );
}

#[gpui::test]
fn enter_only_sends_the_finished_multiline_prompt_once(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("  ");
    cx.simulate_keystrokes("enter secondary-a");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    cx.simulate_input("第一行 🌍");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("second");
    cx.simulate_keystrokes("enter enter");
    draw(cx);
    assert_eq!(chat.text(cx), "");
    assert!(cx.debug_bounds(SENT_TURN_HEADER).is_some());
    assert!(cx.debug_bounds("agent-empty-state").is_none());
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].prompt_text(), "第一行 🌍\nsecond");
}

#[gpui::test]
fn refused_image_only_message_can_be_retried_without_pasting_again(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    paste(cx);
    chat.machine.refuse_once();
    click(cx, ACTION);
    assert!(cx.debug_bounds(ERROR).is_some());
    assert!(
        cx.debug_bounds(IMAGE).is_some(),
        "rejected image disappeared"
    );
    assert!(
        chat.ctrl
            .reference_preview(&chat.ctrl.snapshot().references[0].id)
            .is_some()
    );
    click(cx, ACTION);
    assert!(cx.debug_bounds(ERROR).is_none() && cx.debug_bounds(IMAGE).is_none());
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].parts, turns[1].parts);
    assert_ne!(turns[0].request_id, turns[1].request_id);
}

#[gpui::test]
fn refused_mention_keeps_its_utf16_span_and_exact_workspace_target(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("📁 查 ");
    let entry = WorkspaceEntry {
        relative_path: "my folder/笔记.md".into(),
        local_path: None,
        is_dir: false,
    };
    drop(
        chat.ctrl
            .add_workspace_entries(vec![entry.clone(), entry.clone()]),
    );
    draw(cx);
    drop(chat.ctrl.add_workspace_entries(vec![entry]));
    draw(cx);
    let draft = chat.text(cx);
    let spans = chat.ctrl.snapshot().draft_mentions;
    assert_eq!(spans.len(), 1);
    chat.machine.refuse_once();
    click(cx, ACTION);
    assert!(cx.debug_bounds(ERROR).is_some());
    assert_eq!(chat.text(cx), draft);
    assert_eq!(chat.ctrl.snapshot().draft_mentions, spans);
    assert_eq!(chat.ctrl.snapshot().references.len(), 1);
    click(cx, ACTION);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].parts, turns[1].parts);
    assert!(
        matches!(&turns[1].parts[1],InputPart::WorkspaceMention {relative_path,..} if relative_path=="my folder/笔记.md")
    );
}

#[gpui::test]
fn removing_a_pasted_image_does_not_remove_or_send_the_draft(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("only this");
    paste(cx);
    let id = chat.ctrl.snapshot().references[0].id.clone();
    let card = cx
        .debug_bounds("agent-attachment:pasted-image-1.png:ready")
        .unwrap();
    cx.simulate_mouse_move(card.center(), None, gpui::Modifiers::default());
    click(cx, IMAGE);
    assert!(cx.debug_bounds(IMAGE).is_none());
    assert!(chat.ctrl.reference_preview(&id).is_none());
    assert_eq!(chat.text(cx), "only this");
    click(cx, ACTION);
    let turns = chat.machine.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(
        turns[0].parts,
        [InputPart::Text {
            text: "only this".into()
        }]
    );
}

#[gpui::test]
fn unconfirmed_delivery_does_not_offer_the_same_payload_for_accidental_resend(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("only once");
    paste(cx);
    *chat.machine.refuse.lock().unwrap() =
        Some(SessionPortError::outcome_unknown("Check delivery"));
    click(cx, ACTION);
    assert!(cx.debug_bounds("agent-status:Check delivery").is_some());
    assert!(cx.debug_bounds(IMAGE).is_none());
    assert_eq!(chat.text(cx), "");
    cx.simulate_keystrokes("enter");
    click(cx, ACTION);
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
}

#[gpui::test]
fn editing_while_sending_keeps_the_new_draft_when_accepted(cx: &mut TestAppContext) {
    edit_while_sending(cx, false);
}
#[gpui::test]
fn editing_while_sending_never_mixes_a_refused_image_into_a_new_draft(cx: &mut TestAppContext) {
    edit_while_sending(cx, true);
}
fn edit_while_sending(cx: &mut TestAppContext, refused: bool) {
    let (chat, cx) = setup(cx, None);
    cx.simulate_input("first");
    paste(cx);
    if refused {
        chat.machine.refuse_once();
    }
    let release = chat.machine.delay(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(chat.ctrl.snapshot().submitting);
    assert_eq!(chat.text(cx), "");
    assert!(cx.debug_bounds(IMAGE).is_none());
    cx.simulate_input("next 📝");
    cx.simulate_keystrokes("enter");
    click(cx, ACTION);
    release.send(()).unwrap();
    chat.until(cx, |_| !chat.ctrl.snapshot().submitting);
    // The receipt can arrive between the last draw and the controller read.
    // Render the settled state before checking both accepted and refused sends.
    draw(cx);
    assert_eq!(chat.text(cx), "next 📝");
    assert_eq!(cx.debug_bounds(ERROR).is_some(), refused);
    assert!(cx.debug_bounds(IMAGE).is_none());
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
    assert!(chat.machine.controls.lock().unwrap().is_empty());
}

#[gpui::test]
fn queue_button_sends_a_new_turn_and_a_full_queue_keeps_the_draft(cx: &mut TestAppContext) {
    let mut caps = MachineCapabilities::remote_computer(vec![]);
    caps.supports_queue = true;
    let (chat, cx) = setup_on(cx, caps, Some(running()));
    cx.simulate_input("next");
    draw(cx);
    *chat.machine.refuse.lock().unwrap() = Some(SessionPortError::conflict("Queue full"));
    click(cx, ACTION);
    assert_eq!(chat.text(cx), "next");
    assert_eq!(chat.machine.turns.lock().unwrap().len(), 1);
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    click(cx, ACTION);
    assert_eq!(chat.text(cx), "");
    assert_eq!(
        chat.ctrl.projection().turns.last().unwrap().status,
        "queued"
    );
    assert_eq!(chat.ctrl.projection().running_turn(), Some("run-1"));
    click(cx, ACTION);
    assert_eq!(
        *chat.machine.controls.lock().unwrap(),
        [("run-1".into(), SessionControlAction::Stop)]
    );
}

#[gpui::test]
fn steer_alone_does_not_enable_ordinary_sends_during_a_turn(cx: &mut TestAppContext) {
    let mut caps = MachineCapabilities::remote_computer(vec![]);
    caps.supports_steer = true;
    let (chat, cx) = setup_on(cx, caps, Some(running()));
    cx.simulate_input("not a steer");
    cx.simulate_keystrokes("enter");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert!(chat.machine.controls.lock().unwrap().is_empty());
    assert_eq!(chat.text(cx), "not a steer");
}

#[gpui::test]
fn stop_during_a_question_restores_send_without_losing_partial_output(cx: &mut TestAppContext) {
    let mut run = questions(1);
    run.assistant_text = "retained answer".into();
    let (chat, cx) = setup(cx, Some(run));
    cx.simulate_input("follow up");
    cx.simulate_keystrokes("enter");
    assert!(chat.machine.turns.lock().unwrap().is_empty());
    assert!(cx.debug_bounds(SKIP).is_some());
    let release = chat.machine.delay(cx);
    click(cx, ACTION);
    assert!(chat.ctrl.snapshot().stopping);
    assert!(cx.debug_bounds(SKIP).is_none());
    click(cx, ACTION);
    release.send(()).unwrap();
    // The stop receipt can arrive between a draw and the controller read.
    // Wait for the rendered turn to catch up within the same deadline.
    chat.until(cx, |cx| {
        let state = chat.ctrl.snapshot();
        !state.running() && !state.stopping && cx.debug_bounds(INITIAL_TURN_HEADER).is_none()
    });
    assert!(cx.debug_bounds(LIVE).is_none() && cx.debug_bounds(SKIP).is_none());
    assert_eq!(shown_turns(&chat.ctrl)[0].answer, "retained answer");
    assert_eq!(chat.text(cx), "follow up");
    click(cx, ACTION);
    assert_eq!(
        *chat.machine.controls.lock().unwrap(),
        [("run-1".into(), SessionControlAction::Stop)]
    );
    assert_eq!(
        chat.machine.turns.lock().unwrap()[0].prompt_text(),
        "follow up"
    );
    assert!(cx.debug_bounds(SENT_TURN_HEADER).is_some());
}

#[gpui::test]
fn refused_stop_restores_permission_then_a_successful_stop_clears_the_error(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, Some(permissions(1)));
    chat.machine.refuse_once();
    click(cx, ACTION);
    assert!(cx.debug_bounds(ERROR).is_some() && cx.debug_bounds(ALLOW).is_some());
    click(cx, ACTION);
    assert!(!chat.ctrl.snapshot().running());
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert!(
        cx.debug_bounds(ERROR).is_none(),
        "stop error survived confirmation"
    );
}

#[gpui::test]
fn a_refused_approval_can_be_declined_instead_without_a_stale_error(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(permissions(1)));
    chat.machine.refuse_once();
    click(cx, ALLOW);
    assert!(cx.debug_bounds(ERROR).is_some());
    click(cx, DENY);
    assert!(chat.ctrl.snapshot().running());
    assert!(cx.debug_bounds(ALLOW).is_none());
    assert!(
        cx.debug_bounds(ERROR).is_none(),
        "approval error survived confirmation"
    );
    assert!(matches!(
        chat.machine.controls.lock().unwrap()[1].1,
        SessionControlAction::ResolveApproval { allow: false, .. }
    ));
}

#[gpui::test]
fn a_failed_question_keeps_the_answer_until_confirmed_and_returns_typing_to_chat(
    cx: &mut TestAppContext,
) {
    let (chat, cx) = setup(cx, Some(questions(1)));
    cx.simulate_input("draft");
    click(cx, OTHER);
    cx.simulate_input("其他 🌍");
    chat.machine.refuse_once();
    click(cx, CONTINUE);
    assert!(cx.debug_bounds(ERROR).is_some());
    click(cx, CONTINUE);
    assert!(cx.debug_bounds(SKIP).is_none());
    assert!(
        cx.debug_bounds(ERROR).is_none(),
        "answer error survived confirmation"
    );
    cx.simulate_input("!");
    assert_eq!(chat.text(cx), "draft!");
    let controls = chat.machine.controls.lock().unwrap();
    assert_eq!(controls.len(), 2);
    assert_eq!(controls[0], controls[1]);
    assert!(
        matches!(&controls[1].1,SessionControlAction::ResolveQuestion {answers,..} if answers[0].answers==["其他 🌍"])
    );
}

#[gpui::test]
fn queued_questions_never_reuse_the_previous_choice(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(questions(3)));
    for index in 0..3 {
        click(cx, CONTINUE);
        assert_eq!(chat.machine.controls.lock().unwrap().len(), index);
        click(
            cx,
            if index == 1 {
                "agent-question:0:0"
            } else {
                "agent-question:0:1"
            },
        );
        click(cx, CONTINUE);
        assert!(
            matches!(&chat.machine.controls.lock().unwrap()[index].1,SessionControlAction::ResolveQuestion {request_id,answers,..} if request_id==&format!("ask-{index}") && answers[0].answers==[if index==1 {"A"} else {"B"}])
        );
    }
    assert!(cx.debug_bounds(SKIP).is_none());
    assert!(chat.ctrl.snapshot().running());
}

#[gpui::test]
fn five_decisions_release_the_whole_dock_space_while_the_run_is_live(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(permissions(5)));
    cx.simulate_input("draft");
    draw(cx);
    let before = cx.debug_bounds("agent-dock").unwrap();
    for index in 0..5 {
        let allow = index % 2 == 0;
        click(cx, if allow { ALLOW } else { DENY });
        assert!(
            matches!(&chat.machine.controls.lock().unwrap()[index].1,SessionControlAction::ResolveApproval {call_id,allow:accepted,..} if call_id==&format!("call-{index}") && *accepted==allow)
        );
        assert_eq!(cx.debug_bounds(ALLOW).is_some(), index != 4);
        assert_eq!(chat.text(cx), "draft");
    }
    let after = cx.debug_bounds("agent-dock").unwrap();
    assert!(
        before.size.height > after.size.height + px(50.),
        "blank dock: {before:?} -> {after:?}"
    );
    assert!(chat.ctrl.snapshot().running());
    cx.simulate_input("!");
    assert_eq!(chat.text(cx), "draft!");
}

#[gpui::test]
fn a_push_while_writing_an_answer_does_not_steal_the_editor(cx: &mut TestAppContext) {
    let (chat, cx) = setup(cx, Some(questions(1)));
    cx.simulate_input("not the answer");
    click(cx, OTHER);
    cx.simulate_input("前");
    chat.machine
        .push(|run| run.assistant_text = "progress".into());
    draw(cx);
    cx.simulate_input("后");
    click(cx, CONTINUE);
    assert_eq!(chat.text(cx), "not the answer");
    assert!(
        matches!(&chat.machine.controls.lock().unwrap()[0].1,SessionControlAction::ResolveQuestion {answers,..} if answers[0].answers==["前后"])
    );
}
