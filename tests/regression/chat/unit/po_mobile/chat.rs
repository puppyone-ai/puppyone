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
    let (result, initial) = cache.project(&UnifiedSessionState::default(), &projection, true);
    assert_eq!(initial.len(), result.len());
    let (same, diff) = cache.project(&UnifiedSessionState::default(), &projection, false);
    assert!(diff.is_empty());
    assert!(Arc::ptr_eq(&same[0], &result[0]));
    assert_eq!(
        cache
            .project(&UnifiedSessionState::default(), &projection, true)
            .1
            .len(),
        initial.len()
    );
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
            reach: Arc::new(Mutex::new(None)),
        };
        (chat, forward)
    }

    #[test]
    fn an_approval_patch_tracks_its_turn_through_queueing_reordering_and_reused_ids() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/mobile-chat.json")).unwrap();
        let port = FakeSessionPort::new();
        {
            let mut display = port.projection.lock().unwrap();
            display.running_turn_id = Some("t0".into());
            for (i, row) in fixture["turns"].as_array().unwrap().iter().enumerate() {
                let id = row["id"].as_str().unwrap().to_owned();
                let part_id = format!("prompt:{id}");
                display.turns.push(Arc::new(Turn {
                    id: id.clone(),
                    status: if i == 0 { "running" } else { "queued" }.into(),
                    part_ids: vec![part_id.clone()],
                    ..Default::default()
                }));
                display.parts.push(Arc::new(Part {
                    id: part_id.clone(),
                    turn_id: Some(id.clone()),
                    kind: "user".into(),
                    text: row["prompt"].as_str().unwrap().into(),
                    submission_id: Some(format!("first-{i}")),
                    ..Default::default()
                }));
                display.rows.push(Arc::new(TimelineRow {
                    id: id.clone(),
                    part_id,
                    turn_id: Some(id),
                    kind: "user".into(),
                    ..Default::default()
                }));
            }
            display.approvals = ["retired", "t0"]
                .map(|id| {
                    Arc::new(Approval {
                        request_id: "approve-1".into(),
                        turn_id: id.into(),
                        title: "Write report".into(),
                        available_decisions: vec!["accept".into(), "cancel".into()],
                        ..Default::default()
                    })
                })
                .to_vec();
        }
        {
            let mut status = port.status.lock().unwrap();
            status.running = true;
            status.pending_request_id = Some("second".into());
            status.pending_prompt = Some("Continue".into());
        }
        let events = CountingChatEvents::new();
        let (chat, forward) = make_live_chat(port.clone(), events.clone());
        assert!(events.wait_until(Duration::from_secs(5), || chat.info().approval.is_some()));
        let full = chat.read_update(0);
        assert_eq!(full.info.progress, ChatProgress::Approval);
        let a = full.info.approval.unwrap();
        assert_eq!(
            serde_json::json!({
                "turnId": a.turn_id, "actionId": a.action_id, "title": a.title,
                "canAllowOnce": a.can_allow_once, "canAllowAlways": a.can_allow_always,
                "canDeny": a.can_deny, "resolving": a.resolving
            }),
            fixture["approval"]
        );
        let rows: Vec<_> = full
            .info
            .turns
            .iter()
            .map(|t| {
                serde_json::json!({
                    "id":t.id, "prompt":t.prompt, "running":t.running, "queued":t.queued
                })
            })
            .collect();
        assert_eq!(serde_json::json!(rows), fixture["turns"]);
        let out = full.info.outgoing.unwrap();
        assert_eq!(
            serde_json::json!({"id":out.id,"prompt":out.prompt}),
            fixture["outgoing"]
        );
        assert_eq!(out.delivery, MessageDelivery::Sending);
        chat.approve(a.action_id.clone(), ApprovalDecision::Always);
        {
            let mut projection = port.projection.lock().unwrap();
            Arc::make_mut(&mut projection.approvals[1]).reply_status =
                Some("outcome-unknown".into());
        }
        port.notify();
        let patch = chat.read_update(full.revision);
        assert!(!patch.reset && patch.info.turns.is_empty());
        assert!(patch.info.approval.unwrap().resolving);
        chat.approve(a.action_id.clone(), ApprovalDecision::Once);
        {
            let mut display = port.projection.lock().unwrap();
            display.turns.reverse();
            display.running_turn_id = Some("t1".into());
            Arc::make_mut(&mut display.turns[0]).status = "running".into();
            Arc::make_mut(&mut display.turns[1]).status = "completed".into();
            Arc::make_mut(&mut display.parts[1]).submission_id = Some("second".into());
            let request = Arc::make_mut(&mut display.approvals[1]);
            request.reply_status = None;
            request.turn_id = "t1".into();
        }
        port.notify();
        let reordered = chat.read_update(patch.revision);
        assert_eq!(reordered.order, ["t1", "t0"]);
        assert!(!reordered.reset && reordered.info.outgoing.is_none());
        let new = reordered.info.approval.unwrap();
        assert_ne!(new.action_id, a.action_id);
        chat.approve(a.action_id, ApprovalDecision::Once);
        chat.approve(new.action_id, ApprovalDecision::Deny);
        assert!(events.wait_until(Duration::from_secs(5), || {
            !port.controls.lock().unwrap().is_empty()
        }));
        {
            let controls = port.controls.lock().unwrap();
            assert_eq!(controls.len(), 1);
            assert_eq!(controls[0].0, "t1");
            assert!(matches!(&controls[0].1,
                SessionControlAction::ResolveApproval { decision: Some(id), allow: false, .. } if id == "cancel"));
        }
        {
            let mut display = port.projection.lock().unwrap();
            display.turns.pop();
            display.approvals.clear();
            display.running_turn_id = None;
            Arc::make_mut(&mut display.turns[0]).status = "queued".into();
        }
        port.notify();
        let deleted = chat.read_update(reordered.revision);
        assert_eq!(deleted.order, ["t1"]);
        assert_eq!(deleted.info.progress, ChatProgress::Queued);
        assert!(deleted.info.approval.is_none());
        let reset = chat.read_update(full.revision);
        assert!(reset.reset);
        assert_eq!(reset.order, deleted.order);
        assert_eq!(reset.info.turns.len(), 1);
        chat.leave();
        drop(chat);
        forward.join().unwrap();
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
        assert_eq!(
            info.outgoing.as_ref().map(|m| m.prompt.as_str()),
            Some("Check status")
        );
        assert!(info.running);
        assert!(
            !info.read_only,
            "a port without takeover does not imply read-only"
        );
        let approval = info.approval.expect("projected approval");
        assert_eq!(approval.turn_id, "turn-live");
        assert_eq!(info.progress, ChatProgress::Approval);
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
        chat.approve(approval.action_id, ApprovalDecision::Once);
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
                    && info.approval.is_some_and(|a| {
                        a.action_id == action_id(&port.projection.lock().unwrap().approvals[0])
                            && !a.resolving
                    })
            }));
            chat.approve("stale-request".into(), decision);
            let action = chat.info().approval.unwrap().action_id;
            chat.approve(action, decision);
            assert!(events.wait_until(Duration::from_secs(5), || {
                port.controls.lock().unwrap().iter().any(|(_, action)| {
                    matches!(action, SessionControlAction::ResolveApproval { call_id, .. }
                        if call_id == request_id)
                })
            }));
        }
        // An accepted transport receipt must cover the gap before the next
        // display. A second tap on the unchanged card must not dispatch.
        assert!(events.wait_until(Duration::from_secs(5), || !chat.controller.snapshot().resolving));
        let waiting = chat.info().approval.unwrap();
        assert!(waiting.resolving);
        chat.approve(waiting.action_id, ApprovalDecision::Once);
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
        let failed = chat.info().outgoing.unwrap();
        assert_eq!(failed.prompt, "Will fail");
        assert_eq!(failed.delivery, MessageDelivery::Refused);
        let old = failed.retry_id.unwrap();
        chat.dismiss_error();
        assert_eq!(chat.info().error, None);
        assert!(chat.retry_refused(old.clone()).is_err());

        // Retry preserves the structured reference and consumes only this
        // refusal. Never send the rendered "@..." preview as the new draft.
        chat.send_workspace_files("Review".into(), vec!["Docs/My File.md".into()]).unwrap();
        assert!(events.wait_until(Duration::from_secs(5), || {
            chat.info().outgoing.is_some_and(|item| item.retry_id.is_some())
        }));
        let retry = chat.info().outgoing.unwrap().retry_id.unwrap();
        assert!(chat.retry_refused(old).is_err());
        port.fail_submit.store(false, Ordering::SeqCst);
        let count = port.submitted.lock().unwrap().len();
        chat.retry_refused(retry.clone()).unwrap();
        assert!(chat.retry_refused(retry).is_err());
        assert!(events.wait_until(Duration::from_secs(5), || {
            port.submitted.lock().unwrap().len() == count + 1
        }));
        {
            let sent = port.submitted.lock().unwrap();
            assert_eq!(sent[count].workspace_mentions(), vec!["Docs/My File.md"]);
            assert_eq!(sent[count].parts[0], InputPart::Text { text: "Review".into() });
        }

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
