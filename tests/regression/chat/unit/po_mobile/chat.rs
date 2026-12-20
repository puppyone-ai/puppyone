use super::*;
use po_contracts::agent::contract::dto::{TimelineRow, Turn};

fn make_tool(
    id: &str,
    kind: &str,
    tool: &str,
    status: &str,
    path_or_cmd: &str,
    seq: i64,
) -> Arc<Part> {
    let mut detail = serde_json::Map::new();
    detail.insert("tool".into(), serde_json::json!(tool));
    if kind == "command" || tool == "bash" {
        detail.insert("command".into(), serde_json::json!(path_or_cmd));
    } else {
        detail.insert("path".into(), serde_json::json!(path_or_cmd));
    }
    Arc::new(Part {
        id: id.into(),
        kind: kind.into(),
        status: status.into(),
        detail: serde_json::from_value(serde_json::Value::Object(detail)).unwrap(),
        turn_id: Some("turn-1".into()),
        sequence: seq,
        ..Part::default()
    })
}

#[test]
fn turns_apply_core_visibility_tool_folding_and_markdown_parsing() {
    let user = Arc::new(Part {
        id: "u1".into(),
        kind: "user".into(),
        text: "Inspect files and run tests".into(),
        turn_id: Some("turn-1".into()),
        sequence: 1,
        ..Part::default()
    });
    let usage = Arc::new(Part {
        id: "usage1".into(),
        kind: "usage".into(),
        turn_id: Some("turn-1".into()),
        sequence: 2,
        ..Part::default()
    });
    let read1 = make_tool("r1", "tool", "read", "completed", "src/a.rs", 3);
    let read2 = make_tool("r2", "tool", "read", "completed", "src/b.rs", 4);
    let cmd1 = make_tool("c1", "command", "bash", "completed", "cargo check", 5);
    let cmd2 = make_tool("c2", "command", "bash", "completed", "cargo test", 6);
    let edit = make_tool("e1", "file-change", "edit", "completed", "src/a.rs", 7);
    let assistant = Arc::new(Part {
        id: "a1".into(),
        kind: "assistant".into(),
        text: "## Done\n\n| File | Status |\n| --- | --- |\n| `src/a.rs` | OK |".into(),
        turn_id: Some("turn-1".into()),
        sequence: 8,
        ..Part::default()
    });

    let parts = vec![user, usage, read1, read2, cmd1, cmd2, edit, assistant];
    let rows: Vec<Arc<TimelineRow>> = parts
        .iter()
        .map(|p| {
            Arc::new(TimelineRow {
                id: format!("row:{}", p.id),
                part_id: p.id.clone(),
                turn_id: p.turn_id.clone(),
                kind: p.kind.clone(),
                sequence: p.sequence,
                updated_sequence: Some(p.sequence),
                estimated_height: 32.0,
            })
        })
        .collect();
    let part_ids: Vec<String> = parts.iter().map(|p| p.id.clone()).collect();
    let mut projection = AgentProjection::default();
    projection.turns = vec![Arc::new(Turn {
        id: "turn-1".into(),
        status: "completed".into(),
        part_ids,
        ..Turn::default()
    })];
    projection.parts = parts;
    projection.rows = rows;

    let mut cache = TurnCache::default();
    let (result, initial) = cache.project(&projection, true);
    assert_eq!(initial.len(), result.len());
    let (same, diff) = cache.project(&projection, false);
    assert!(diff.is_empty());
    assert!(Arc::ptr_eq(&same[0], &result[0]));
    assert_eq!(cache.project(&projection, true).1.len(), initial.len());
    assert_eq!(result.len(), 1);
    let t = &result[0];
    assert_eq!(t.prompt, "Inspect files and run tests");
    // 2 reads folded -> 1 Explored group; 2 cmds folded -> 1 Commands group; 1 edit standalone; usage filtered out.
    assert_eq!(t.steps.len(), 3, "got steps: {:?}", t.steps);
    assert_eq!(t.steps[0].kind, StepLane::Explore);
    assert_eq!(t.steps[0].items.len(), 2);
    assert_eq!(t.steps[1].kind, StepLane::Run);
    assert_eq!(t.steps[1].items.len(), 2);
    assert_eq!(t.steps[2].kind, StepLane::Edit);
    assert!(t.steps[2].items.is_empty());

    assert!(matches!(
        t.answer_blocks[0],
        MdBlockInfo::Heading { level: 2, .. }
    ));
    assert!(
        t.answer_blocks
            .iter()
            .any(|b| matches!(b, MdBlockInfo::Table { .. }))
    );
}

fn turn_asking(prompt: &str) -> TurnInfo {
    TurnInfo {
        id: format!("t-{prompt}"),
        prompt: prompt.into(),
        sender: None,
        steps: Vec::new(),
        answer: String::new(),
        answer_blocks: Vec::new(),
        running: true,
        status: "running".into(),
        started_at_ms: None,
        duration_ms: None,
    }
}

/// A failed turn tells the phone why, in the same words desktop uses;
/// a turn that ended well says nothing.
#[test]
fn a_failed_turn_tells_the_phone_why() {
    po_platform::localization::set_current("en");
    let mut state = UnifiedSessionState {
        exceptional_state: Some("failed".into()),
        exceptional_code: Some("Unavailable".into()),
        exceptional_message: Some("Codex is disconnected.".into()),
        ..UnifiedSessionState::default()
    };
    assert_eq!(
        turn_ending(&state).as_deref(),
        Some("This reply couldn't finish. Codex is disconnected.")
    );
    state.exceptional_message = None;
    assert_eq!(
        turn_ending(&state).as_deref(),
        Some("This reply couldn't finish. No reason was given.")
    );
    state.exceptional_state = None;
    assert_eq!(turn_ending(&state), None);
}

fn sent(text: &str, after: usize) -> Option<Sent> {
    Some(Sent {
        text: text.into(),
        after,
        error: None,
    })
}

#[test]
fn a_sent_message_shows_until_its_turn_arrives() {
    let earlier = vec![turn_asking("hi")];
    let mut slot = sent("hi", 1);
    // Waking the computer: only the earlier "hi" is there.
    assert_eq!(
        settle_sent(&mut slot, true, false, &earlier),
        (Some("hi".into()), None)
    );
    // The machine has it: its own turn, asking the same.
    let arrived = vec![turn_asking("hi"), turn_asking(" hi ")];
    assert_eq!(settle_sent(&mut slot, true, false, &arrived), (None, None));
    assert!(slot.is_none());
}

#[test]
fn a_message_that_could_not_go_stays_with_why() {
    let mut slot = sent("fix the build", 0);
    // The computer's Host never came: the client holds the error.
    assert_eq!(
        settle_sent(&mut slot, false, true, &[] as &[TurnInfo]),
        (Some("fix the build".into()), None)
    );
    // Refused before it went out: the message carries its own error.
    slot.as_mut().unwrap().error = Some("Not signed in.".into());
    assert_eq!(
        settle_sent(&mut slot, false, false, &[] as &[TurnInfo]),
        (Some("fix the build".into()), Some("Not signed in.".into()))
    );
    assert!(slot.is_some());
}

#[test]
fn a_turn_worded_differently_still_replaces_the_message_once_sent() {
    let mut slot = sent("make it faster", 0);
    let reworded = vec![turn_asking("[Phone] make it faster")];
    // Still sending: it may not be ours yet.
    assert_eq!(
        settle_sent(&mut slot, true, false, &reworded).0.as_deref(),
        Some("make it faster")
    );
    // Sent, nothing failed, and the display grew: that turn is it.
    assert_eq!(
        settle_sent(&mut slot, false, false, &reworded),
        (None, None)
    );
}

mod live_chat_tests {
    use super::*;
    use po_contracts::agent::contract::dto::{Approval, Turn};
    use po_contracts::agent::contract::session_port::{
        DisplayRead, DurableRun, DurableRunState, MachineCapabilities, SessionControlAction,
        SessionPortError, SessionPortErrorCode, SessionStatus, SessionSummary, SubmitTurn,
        TeamSessionMeta,
    };
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    type WakeCallback = Arc<dyn Fn() + Send + Sync>;

    struct FakeSessionPort {
        submitted: Mutex<Vec<SubmitTurn>>,
        controls: Mutex<Vec<(String, SessionControlAction)>>,
        fail_submit: AtomicBool,
        status: Mutex<SessionStatus>,
        projection: Mutex<AgentProjection>,
        revision: AtomicU64,
        wake: Arc<Mutex<Option<WakeCallback>>>,
        wake_unsubscribed: Arc<AtomicBool>,
        wake_invocations: AtomicUsize,
        session_closed: AtomicBool,
    }

    impl FakeSessionPort {
        fn new() -> Arc<Self> {
            let status = SessionStatus {
                session_id: Some("sess-1".into()),
                record_title: Some("Bridge chat".into()),
                team: TeamSessionMeta {
                    owner_user_id: Some("teammate-user".into()),
                    ..TeamSessionMeta::default()
                },
                ..SessionStatus::default()
            };
            Arc::new(Self {
                submitted: Mutex::new(Vec::new()),
                controls: Mutex::new(Vec::new()),
                fail_submit: AtomicBool::new(false),
                status: Mutex::new(status),
                projection: Mutex::new(AgentProjection::default()),
                revision: AtomicU64::new(1),
                wake: Arc::new(Mutex::new(None)),
                wake_unsubscribed: Arc::new(AtomicBool::new(false)),
                wake_invocations: AtomicUsize::new(0),
                session_closed: AtomicBool::new(false),
            })
        }

        fn notify(&self) {
            self.revision.fetch_add(1, Ordering::SeqCst);
            if let Some(cb) = self.wake.lock().unwrap().clone() {
                self.wake_invocations.fetch_add(1, Ordering::SeqCst);
                cb();
            }
        }
    }

    impl AgentSessionPort for FakeSessionPort {
        fn capabilities(&self) -> MachineCapabilities {
            MachineCapabilities {
                supports_approvals: true,
                ..MachineCapabilities::default()
            }
        }

        fn list_sessions(&self, _limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
            Ok(Vec::new())
        }

        fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
            if self.fail_submit.load(Ordering::SeqCst) {
                return Err(SessionPortError::new(
                    SessionPortErrorCode::Internal,
                    "submit rejected",
                    false,
                ));
            }
            self.submitted.lock().unwrap().push(turn.clone());
            Ok(DurableRun {
                id: "run-1".into(),
                session_id: turn.session_id.unwrap_or_else(|| "sess-created".into()),
                request_id: turn.request_id,
                state: DurableRunState::Running,
                ..DurableRun::default()
            })
        }

        fn control(
            &self,
            run_id: &str,
            action: SessionControlAction,
        ) -> Result<DurableRun, SessionPortError> {
            self.controls
                .lock()
                .unwrap()
                .push((run_id.to_owned(), action));
            Ok(DurableRun {
                id: run_id.to_owned(),
                session_id: "sess-1".into(),
                state: DurableRunState::Running,
                ..DurableRun::default()
            })
        }

        fn status(&self, _session_id: Option<&str>) -> SessionStatus {
            self.status.lock().unwrap().clone()
        }

        fn read_display(
            &self,
            _session_id: Option<&str>,
            after_revision: u64,
        ) -> Result<DisplayRead, SessionPortError> {
            let rev = self.revision.load(Ordering::SeqCst);
            if after_revision >= rev {
                return Ok(DisplayRead::Unchanged);
            }
            Ok(DisplayRead::Reset {
                revision: rev,
                display: Box::new(self.projection.lock().unwrap().clone()),
            })
        }

        fn subscribe_wake(
            &self,
            wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Option<Box<dyn FnOnce() + Send>> {
            *self.wake.lock().unwrap() = Some(wake);
            let wake_slot = self.wake.clone();
            let unsubscribed = self.wake_unsubscribed.clone();
            Some(Box::new(move || {
                *wake_slot.lock().unwrap() = None;
                unsubscribed.store(true, Ordering::SeqCst);
            }))
        }

        fn close_session(&self) {
            self.session_closed.store(true, Ordering::SeqCst);
        }
    }

    struct CountingChatEvents {
        count: AtomicUsize,
        lock: Mutex<()>,
        cond: Condvar,
    }

    impl CountingChatEvents {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                count: AtomicUsize::new(0),
                lock: Mutex::new(()),
                cond: Condvar::new(),
            })
        }

        fn wait_until(&self, timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
            let deadline = Instant::now() + timeout;
            let mut guard = self.lock.lock().unwrap();
            while !pred() {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return false;
                }
                let (next, _) = self
                    .cond
                    .wait_timeout(guard, rem.min(Duration::from_millis(25)))
                    .unwrap();
                guard = next;
            }
            true
        }
    }

    impl ChatEvents for CountingChatEvents {
        fn changed(&self) {
            self.count.fetch_add(1, Ordering::SeqCst);
            self.cond.notify_all();
        }
    }

    fn make_live_chat(
        port: Arc<FakeSessionPort>,
        events: Arc<CountingChatEvents>,
    ) -> (LiveChat, std::thread::JoinHandle<()>) {
        let (wake, changes) = Wake::channel();
        let controller = UnifiedSessionController::new(
            port,
            Some("sess-1".into()),
            Some("current-user".into()),
            wake,
        );
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        let forward = std::thread::spawn(move || {
            while changes.recv_blocking().is_ok() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                events.changed();
            }
        });
        let chat = LiveChat {
            target: None,
            cache: Mutex::default(),
            controller,
            closed,
            sent: Mutex::new(None),
            reach: Arc::new(Mutex::new(None)),
        };
        (chat, forward)
    }

    #[test]
    fn live_chat_exports_info_send_stop_approve_dismiss_error_and_leave() {
        let port = FakeSessionPort::new();
        {
            let mut proj = port.projection.lock().unwrap();
            proj.turns = vec![Arc::new(Turn {
                id: "turn-live".into(),
                status: "running".into(),
                ..Turn::default()
            })];
            proj.approvals = vec![Arc::new(Approval {
                request_id: "req-1".into(),
                turn_id: "turn-live".into(),
                kind: "command".into(),
                title: "  Run deploy  ".into(),
                command: Some("cargo test".into()),
                cwd: Some("/workspace".into()),
                reason: Some("Verify".into()),
                available_decisions: vec![
                    "accept".into(),
                    "acceptForSession".into(),
                    "decline".into(),
                ],
                reply_status: Some("queued".into()),
                ..Approval::default()
            })];
        }
        {
            let mut status = port.status.lock().unwrap();
            status.running = true;
            status.pending_prompt = Some("Check status".into());
        }

        let events = CountingChatEvents::new();
        let (chat, forward) = make_live_chat(port.clone(), events.clone());

        assert!(events.wait_until(Duration::from_secs(5), || {
            let info = chat.info();
            info.approval.is_some() && info.running
        }));

        let info = chat.info();
        assert_eq!(info.session_id.as_deref(), Some("sess-1"));
        assert_eq!(info.title.as_deref(), Some("Bridge chat"));
        assert_eq!(info.pending_prompt.as_deref(), Some("Check status"));
        assert!(info.running);
        assert!(info.teammate, "owner != current_user should mark teammate");
        let approval = info.approval.expect("projected approval");
        assert_eq!(approval.request_id, "req-1");
        assert_eq!(approval.title, "Run deploy");
        assert_eq!(approval.command.as_deref(), Some("cargo test"));
        assert!(approval.can_allow_always);
        assert!(approval.resolving);

        let initial = chat.read_update(0);
        assert!(initial.reset);
        assert_eq!(initial.order, ["turn-live"]);
        let patch = chat.read_update(initial.revision);
        assert!(!patch.reset && patch.info.turns.is_empty());
        let lost = chat.read_update(initial.revision);
        assert!(lost.reset);
        assert_eq!(lost.info.turns[0].id, "turn-live");
        chat.approve("req-1".into(), ApprovalDecision::Once);
        assert!(
            port.controls.lock().unwrap().is_empty(),
            "queued decisions cannot be replayed"
        );

        // send() dispatches text to the session port.
        chat.send("Hello from mobile".into()).unwrap();
        assert!(events.wait_until(Duration::from_secs(5), || {
            !port.submitted.lock().unwrap().is_empty()
        }));
        assert_eq!(
            port.submitted.lock().unwrap()[0].prompt_text(),
            "Hello from mobile"
        );

        // stop() sends Stop control action while running.
        chat.stop();
        assert!(events.wait_until(Duration::from_secs(5), || {
            port.controls
                .lock()
                .unwrap()
                .iter()
                .any(|(_, a)| matches!(a, SessionControlAction::Stop))
        }));

        // The controller only accepts a currently visible, unresolved request.
        // Publish each one and let the previous control finish before replying.
        for (request_id, decision) in [
            ("req-1", ApprovalDecision::Once),
            ("req-2", ApprovalDecision::Always),
            ("req-3", ApprovalDecision::Deny),
        ] {
            {
                let mut projection = port.projection.lock().unwrap();
                let approval = Arc::make_mut(&mut projection.approvals[0]);
                approval.request_id = request_id.into();
                approval.reply_status = None;
            }
            port.notify();
            assert!(events.wait_until(Duration::from_secs(5), || {
                let info = chat.info();
                !info.stopping
                    && info
                        .approval
                        .is_some_and(|a| a.request_id == request_id && !a.resolving)
            }));
            chat.approve("stale-request".into(), decision);
            chat.approve(request_id.into(), decision);
            assert!(events.wait_until(Duration::from_secs(5), || {
                port.controls.lock().unwrap().iter().any(|(_, action)| {
                    matches!(action, SessionControlAction::ResolveApproval { call_id, .. }
                        if call_id == request_id)
                })
            }));
        }
        let decisions: Vec<(String, bool, Option<String>)> = port
            .controls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(_, a)| match a {
                SessionControlAction::ResolveApproval {
                    call_id,
                    allow,
                    decision,
                    ..
                } => Some((call_id.clone(), *allow, decision.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(decisions.len(), 3);
        assert!(decisions.contains(&("req-1".into(), true, Some("accept".into()))));
        assert!(decisions.contains(&("req-2".into(), true, Some("acceptForSession".into()))));
        assert!(decisions.contains(&("req-3".into(), false, Some("decline".into()))));

        // Failed submit sets info().error and dismiss_error() clears it.
        port.fail_submit.store(true, Ordering::SeqCst);
        chat.send("Will fail".into()).unwrap();
        assert!(events.wait_until(Duration::from_secs(5), || {
            chat.info().error.as_deref() == Some("submit rejected")
        }));
        chat.dismiss_error();
        assert_eq!(chat.info().error, None);

        // leave() marks closed, unsubscribes wake, closes the port session, and stops forwarding events.
        assert!(port.wake.lock().unwrap().is_some());
        chat.leave();
        assert!(chat.closed.load(Ordering::SeqCst));
        assert!(port.wake_unsubscribed.load(Ordering::SeqCst));
        assert!(port.session_closed.load(Ordering::SeqCst));
        let invocations_after_leave = port.wake_invocations.load(Ordering::SeqCst);
        port.notify();
        assert_eq!(
            port.wake_invocations.load(Ordering::SeqCst),
            invocations_after_leave
        );
        drop(chat);
        forward
            .join()
            .expect("event forwarding thread exits after leave");
    }
}
