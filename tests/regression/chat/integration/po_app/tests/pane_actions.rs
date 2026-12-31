//! Drive the rendered controls all the way to the machine boundary.
use super::*;
use crate::agent::contract::session_port::{
    DisplayRead, DurableRun, QuestionAnswerEntry, RunEvent, RunEventKind, RunSessions, RunSource,
    SessionControlAction, SessionStatus, SessionSummary, SubmitTurn,
};
use crate::features::chat_session::session::ReplyTarget;
use crate::features::session_ports::{MemoryExecutionMode, MemoryRunSink};
use gpui::{Modifiers, VisualTestContext};

pub(super) fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    draw(cx);
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(at.center(), Modifiers::default());
    draw(cx);
}

#[derive(Default)]
struct StreamingMachine {
    started: Mutex<Vec<(String, String)>>,
    stopped: Mutex<Vec<String>>,
}

impl MemoryBackend for StreamingMachine {
    fn execute_turn(&self, _: MemoryTurnPayload) -> Result<String, SessionPortError> {
        unreachable!("streaming backend")
    }

    fn start_turn(
        &self,
        run_id: &str,
        payload: MemoryTurnPayload,
        sink: MemoryRunSink,
    ) -> Result<MemoryExecutionMode, SessionPortError> {
        self.started
            .lock()
            .unwrap()
            .push((run_id.into(), payload.prompt));
        sink.emit(RunEventKind::TextDelta {
            delta: "partial answer".into(),
        });
        Ok(MemoryExecutionMode::Streaming)
    }

    fn stop_run(&self, run_id: &str) -> Result<(), SessionPortError> {
        self.stopped.lock().unwrap().push(run_id.into());
        Ok(())
    }
}

#[gpui::test]
fn typing_then_sending_and_stopping_targets_the_live_turn_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let machine = Arc::new(StreamingMachine::default());
    let port = Arc::new(MemorySessionPort::new(
        MachineCapabilities::local(vec![], true, false),
        machine.clone(),
    ));
    let (wake, rx) = Wake::channel();
    let ctrl = UnifiedSessionController::new(port, None, None, wake);
    let (panel, cx) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx)
    });
    panel.update_in(cx, |v, window, cx| {
        v.set_presentation(true, true, window, cx);
        v.focus_composer(window, cx);
    });
    draw(cx);
    cx.simulate_input("检查 README");
    click(cx, "agent-composer-action");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !shown_turns(&ctrl)
        .iter()
        .any(|t| t.answer == "partial answer")
    {
        assert!(
            Instant::now() < deadline,
            "send did not reach machine: {:?}",
            ctrl.snapshot()
        );
        draw(cx);
        std::thread::yield_now();
    }
    let started = machine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].1, "检查 README");
    assert!(machine.stopped.lock().unwrap().is_empty());
    click(cx, "agent-composer-action");
    wait_for_settled(&ctrl);
    assert_eq!(*machine.stopped.lock().unwrap(), [started[0].0.clone()]);
    let turns = shown_turns(&ctrl);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].status, "interrupted");
    assert_eq!(turns[0].answer, "partial answer");
}

/// A real session projection with one pending interaction. Only the machine is fake.
struct InteractiveMachine {
    sessions: RunSessions,
    current: Mutex<DurableRun>,
    controls: Mutex<Vec<(String, SessionControlAction)>>,
    release: Option<Mutex<std::sync::mpsc::Receiver<()>>>,
}

impl AgentSessionPort for InteractiveMachine {
    fn calls_return_at_once(&self) -> bool {
        self.release.is_none() // keep the ordinary stale-action assertions synchronous
    }
    fn capabilities(&self) -> MachineCapabilities {
        MachineCapabilities::local(vec![], true, true)
    }
    fn list_sessions(&self, _: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        Ok(Vec::new())
    }
    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let mut run = self.current.lock().unwrap();
        run.prompt = turn.prompt_text();
        run.request_id = turn.request_id;
        self.sessions.track(&run);
        Ok(run.clone())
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
        if let Some(release) = &self.release {
            release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .expect("release decision");
        }
        let mut run = self.current.lock().unwrap();
        match action {
            SessionControlAction::ResolveApproval { call_id, allow, .. } => {
                let tool = run
                    .tools
                    .iter_mut()
                    .find(|tool| tool.call_id == call_id)
                    .unwrap();
                tool.state = if allow { "approved" } else { "rejected" }.into();
            }
            SessionControlAction::ResolveQuestion { request_id, .. } => {
                run.questions.retain(|q| q.request_id != request_id);
            }
            other => panic!("unexpected control: {other:?}"),
        }
        run.sequence += 1;
        run.state = DurableRunState::Running;
        self.sessions.track(&run);
        Ok(run.clone())
    }
    fn status(&self, session: Option<&str>) -> SessionStatus {
        self.sessions.status(session)
    }
    fn read_display(
        &self,
        session: Option<&str>,
        revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session, revision)
    }
}

impl RunSource for InteractiveMachine {
    fn get_runs(&self, _: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        Ok(vec![self.current.lock().unwrap().clone()])
    }
    fn poll_events(&self, id: &str, after: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let run = self.current.lock().unwrap();
        Ok((run.sequence > after)
            .then(|| RunEvent {
                run_id: id.to_owned(),
                seq: run.sequence,
                kind: RunEventKind::Reset {
                    run: Box::new(run.clone()),
                },
            })
            .into_iter()
            .collect())
    }
}

fn resolve_dock(
    cx: &mut TestAppContext,
    approval: bool,
    clicks: &[&'static str],
) -> SessionControlAction {
    exercise_dock(cx, approval, clicks, AnswerFrom::Here).unwrap()
}

enum AnswerFrom {
    Here,
    Elsewhere,
    Delayed,
}

fn exercise_dock(
    cx: &mut TestAppContext,
    approval: bool,
    clicks: &[&'static str],
    source: AnswerFrom,
) -> Option<SessionControlAction> {
    let remote = matches!(source, AnswerFrom::Elsewhere);
    let delayed = matches!(source, AnswerFrom::Delayed);
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let mut run = DurableRun {
        id: "turn-target".into(),
        session_id: "session-target".into(),
        sequence: 1,
        state: DurableRunState::Running,
        ..Default::default()
    };
    if approval {
        run.state = DurableRunState::WaitingApproval;
        run.tools.push(DurableToolCall {
            call_id: "call-target".into(),
            name: "write".into(),
            state: "waiting".into(),
            input: json!({"path":"notes.md"}),
            ..Default::default()
        });
    } else {
        run.questions.push(serde_json::from_value(json!({
            "requestId":"question-target", "questions":[{"question":"Choose", "options":[{"label":"Red"},{"label":"Blue"}]}]
        })).unwrap());
    }
    let (release, wait) = std::sync::mpsc::channel();
    let machine = Arc::new(InteractiveMachine {
        release: delayed.then(|| Mutex::new(wait)),
        sessions: RunSessions::new(None),
        current: Mutex::new(run),
        controls: Mutex::new(vec![]),
    });
    let (wake, rx) = Wake::channel();
    let ctrl = UnifiedSessionController::new(machine.clone(), None, None, wake);
    let (panel, cx) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx)
    });
    panel.update_in(cx, |v, window, cx| {
        v.set_presentation(true, true, window, cx);
        v.controller().set_draft("Ask me".into());
        v.submit(window, cx);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.debug_bounds(clicks[0]).is_none() {
        assert!(
            Instant::now() < deadline,
            "missing {}: {:?}",
            clicks[0],
            ctrl.snapshot()
        );
        draw(cx);
        std::thread::yield_now();
    }
    let (state, display) = ctrl.snapshot_with_display();
    let requests = state.interactions(&display);
    let seen = if approval {
        let current = requests.primary_approval().unwrap();
        let mut stale = current.clone();
        stale.request_id = "replaced".into();
        ctrl.resolve_approval(&ReplyTarget::from(&stale), "accept");
        stale = current.clone();
        stale.turn_id = "old-turn".into();
        ctrl.resolve_approval(&ReplyTarget::from(&stale), "accept");
        stale = current.clone();
        stale.sequence += 1;
        ctrl.resolve_approval(&ReplyTarget::from(&stale), "accept");
        ReplyTarget::from(current)
    } else {
        let current = requests.primary_question().unwrap();
        let mut stale = current.clone();
        stale.request_id = "previous".into();
        ctrl.resolve_question(&ReplyTarget::from(&stale), vec![], true);
        stale = current.clone();
        stale.turn_id = "old-turn".into();
        ctrl.resolve_question(&ReplyTarget::from(&stale), vec![], true);
        stale = current.clone();
        stale.sequence += 1;
        ctrl.resolve_question(&ReplyTarget::from(&stale), vec![], true);
        ReplyTarget::from(current)
    };
    assert!(!ctrl.snapshot().resolving);
    ctrl.set_draft("keep my next message".into());
    if remote {
        // No local click or wake. Only the remote reader can observe this decision.
        let mut run = machine.current.lock().unwrap();
        run.sequence += 1;
        run.state = DurableRunState::Running;
        run.questions.clear();
        run.tools.clear();
    } else {
        for &selector in clicks {
            assert!(machine.controls.lock().unwrap().is_empty());
            click(cx, selector);
        }
        if delayed {
            assert!(ctrl.snapshot().resolving);
            let status = if approval {
                "agent-approval-status:Submitting…"
            } else {
                "agent-question:submitting"
            };
            assert!(
                cx.debug_bounds(status).is_some(),
                "missing immediate feedback: {status}"
            );
            click(
                cx,
                if approval {
                    "agent-approval:accept"
                } else {
                    "agent-question:skip"
                },
            );
            release.send(()).unwrap();
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.debug_bounds(clicks[0]).is_some() {
        assert!(
            Instant::now() < deadline,
            "answered dock still showing: {}",
            clicks[0]
        );
        draw(cx);
        std::thread::yield_now();
    }
    assert!(
        ctrl.snapshot().running(),
        "dismissal must not depend on turn completion"
    );
    assert_eq!(ctrl.snapshot().draft, "keep my next message");
    assert!(!ctrl.snapshot().waiting_approval() && !ctrl.snapshot().waiting_question());
    assert!(cx.debug_bounds("agent-approval:accept").is_none());
    assert!(cx.debug_bounds("agent-question:continue").is_none());
    // A second event that was queued just before the dock disappeared is stale.
    if approval {
        ctrl.resolve_approval(&seen, "accept");
    } else {
        ctrl.resolve_question(&seen, vec![], true);
    }
    assert!(!ctrl.snapshot().resolving);
    ctrl.close();
    let controls = machine.controls.lock().unwrap();
    if remote {
        assert!(controls.is_empty());
        return None;
    }
    assert_eq!(controls.len(), 1);
    assert_eq!(controls[0].0, "turn-target");
    Some(controls[0].1.clone())
}

#[gpui::test]
fn another_client_approving_dismisses_the_card_without_a_local_click(cx: &mut TestAppContext) {
    exercise_dock(cx, true, &["agent-approval:accept"], AnswerFrom::Elsewhere);
}

#[gpui::test]
fn another_client_answering_dismisses_the_question_without_a_local_click(cx: &mut TestAppContext) {
    exercise_dock(cx, false, &["agent-question:skip"], AnswerFrom::Elsewhere);
}

#[gpui::test]
fn delayed_decision_has_feedback_before_the_receipt_and_does_not_reverse(cx: &mut TestAppContext) {
    assert!(matches!(
        exercise_dock(cx, true, &["agent-approval:decline"], AnswerFrom::Delayed),
        Some(SessionControlAction::ResolveApproval { allow: false, .. })
    ));
}

#[gpui::test]
fn delayed_question_shows_submitting_and_cannot_be_skipped_while_answering(
    cx: &mut TestAppContext,
) {
    assert!(matches!(
        exercise_dock(
            cx,
            false,
            &["agent-question:0:1", "agent-question:continue"],
            AnswerFrom::Delayed
        ),
        Some(SessionControlAction::ResolveQuestion {
            rejected: false,
            ..
        })
    ));
}

#[gpui::test]
fn allowing_once_dismisses_the_permission_while_the_same_turn_keeps_running(
    cx: &mut TestAppContext,
) {
    let action = resolve_dock(cx, true, &["agent-approval:accept"]);
    assert!(matches!(action,
        SessionControlAction::ResolveApproval { call_id, allow: true, decision, .. }
            if call_id == "call-target" && decision.as_deref() == Some("accept")
    ));
}

#[gpui::test]
fn declining_targets_the_displayed_tool_and_never_grants_access(cx: &mut TestAppContext) {
    let action = resolve_dock(cx, true, &["agent-approval:decline"]);
    let SessionControlAction::ResolveApproval {
        call_id,
        decision_id,
        allow,
        decision,
    } = action
    else {
        panic!("{action:?}")
    };
    assert_eq!(call_id, "call-target");
    assert!(!decision_id.is_empty());
    assert!(!allow);
    assert_eq!(decision.as_deref(), Some("decline"));
}

#[gpui::test]
fn continuing_sends_the_selected_value_to_the_displayed_question(cx: &mut TestAppContext) {
    assert_eq!(
        resolve_dock(
            cx,
            false,
            &["agent-question:0:1", "agent-question:continue"]
        ),
        SessionControlAction::ResolveQuestion {
            request_id: "question-target".into(),
            rejected: false,
            answers: vec![QuestionAnswerEntry {
                question_id: "0".into(),
                answers: vec!["Blue".into()]
            }],
        }
    );
}

#[gpui::test]
fn skipping_sends_a_rejection_even_after_selecting_an_option(cx: &mut TestAppContext) {
    assert_eq!(
        resolve_dock(cx, false, &["agent-question:0:0", "agent-question:skip"]),
        SessionControlAction::ResolveQuestion {
            request_id: "question-target".into(),
            rejected: true,
            answers: vec![],
        }
    );
}
