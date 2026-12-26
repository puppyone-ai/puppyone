//! Two clients share the real Host dispatcher. Hold the first executor callback
//! open so the second RPC cannot accidentally run after completion.
use super::test_harness::MockServerExecutor;
use super::*;
use crate::agent::contract::session_port::{
    DurableRun, InputPart, ProviderCapability, SessionControlAction, SessionPortError,
    SessionPortErrorCode, SubmitTurn,
};
use po_client::server_access::agent_session::protocol::{
    AgentSessionRequest as Req, AgentSessionResponse as Resp,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

struct Gate {
    inner: MockServerExecutor,
    started: mpsc::Sender<bool>,
    release: Mutex<mpsc::Receiver<Result<(), SessionPortError>>>,
    approvals: AtomicUsize,
}

impl ServerAgentExecutor for Gate {
    fn providers(&self) -> Vec<ProviderCapability> {
        self.inner.providers()
    }
    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        self.inner.execute(ctx)
    }
    fn start_resolve_approval(
        &self,
        _: &str,
        _: &str,
        _: &str,
        allow: bool,
        _: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        if self.approvals.fetch_add(1, Ordering::SeqCst) == 0 {
            self.started.send(allow).unwrap();
            self.release.lock().unwrap().recv().unwrap()?;
        }
        Ok(ServerExecutionMode::Streaming)
    }
}

fn submit(prompt: &str) -> Req {
    Req::Submit {
        turn: SubmitTurn {
            request_id: "stable-request".into(),
            parts: vec![InputPart::Text {
                text: prompt.into(),
            }],
            ..Default::default()
        },
    }
}

fn run(reply: Resp) -> DurableRun {
    let Resp::Run { run } = reply else {
        panic!("missing run")
    };
    run
}

fn approve(id: &str, call: &str, decision: &str, allow: bool) -> Req {
    Req::Control {
        run_id: id.into(),
        action: SessionControlAction::ResolveApproval {
            call_id: call.into(),
            decision_id: decision.into(),
            allow,
            decision: None,
        },
    }
}

fn race(second: &str, allow: bool, error: Option<SessionPortError>) {
    let (started, entered) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let executor = Arc::new(Gate {
        inner: MockServerExecutor {
            calls: AtomicUsize::new(0),
            require_approval: true,
        },
        approvals: AtomicUsize::new(0),
        started,
        release: Mutex::new(resume),
    });
    let host = AgentSessionService::new(executor.clone());
    let id = run(host.handle("folder", submit("review")).unwrap()).id;
    let action = || approve(&id, "call-approval-1", "a", true);
    let retryable = error
        .as_ref()
        .is_some_and(|e| e.code != SessionPortErrorCode::OutcomeUnknown);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| host.handle("folder", action()));
        assert!(
            entered
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("first client")
        );
        let other = host.handle("folder", approve(&id, "call-approval-1", second, allow));
        release.send(error.clone().map_or(Ok(()), Err)).unwrap();
        let first = first.join().unwrap();
        assert_eq!(first.is_err(), error.is_some());
        assert_eq!(
            other.err().map(|e| e.code),
            Some(SessionPortErrorCode::Conflict)
        );
    });
    assert_eq!(executor.approvals.load(Ordering::SeqCst), 1);
    assert_eq!(host.handle("folder", action()).is_ok(), retryable);
    assert_eq!(
        executor.approvals.load(Ordering::SeqCst),
        if retryable { 2 } else { 1 }
    );
}

#[test]
fn another_window_dismisses_the_same_approval_before_the_turn_finishes() {
    use crate::agent::contract::session_port::{
        DurableRunState, apply_run_event, project_durable_runs,
    };
    for allow in [true, false] {
        let (started, _entered) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        release.send(Ok(())).unwrap();
        let host = AgentSessionService::new(Arc::new(Gate {
            inner: MockServerExecutor {
                calls: AtomicUsize::new(0),
                require_approval: true,
            },
            approvals: AtomicUsize::new(0),
            started,
            release: Mutex::new(resume),
        }));
        let mut observer = run(host.handle("folder", submit("review")).unwrap());
        assert_eq!(
            project_durable_runs(&[observer.clone()], None)
                .approvals
                .len(),
            1
        );
        let receipt = run(host
            .handle(
                "folder",
                approve(&observer.id, "call-approval-1", "decision", allow),
            )
            .unwrap());
        assert_eq!(receipt.state, DurableRunState::Running);
        let Resp::Events { events } = host
            .handle(
                "folder",
                Req::PollEvents {
                    run_id: observer.id.clone(),
                    after_seq: observer.sequence,
                },
            )
            .unwrap()
        else {
            panic!("no events")
        };
        for event in &events {
            assert!(apply_run_event(&mut observer, event));
        }
        assert_eq!(observer.sequence, receipt.sequence);
        assert_eq!(observer.state, DurableRunState::Running);
        assert!(
            project_durable_runs(&[observer.clone()], None)
                .approvals
                .is_empty(),
            "stale card after allow={allow}"
        );
        assert_eq!(observer.tools, receipt.tools);
        assert_eq!(
            observer.tools[0].state,
            if allow { "approved" } else { "rejected" }
        );
    }
}

#[test]
fn retiring_a_standalone_request_preserves_the_next_one_and_its_real_result() {
    use crate::agent::contract::session_port::{RunEventKind, apply_run_event, project_durable_runs};
    struct Queue(MockServerExecutor, mpsc::Sender<ServerRunSink>);
    impl ServerAgentExecutor for Queue {
        fn providers(&self) -> Vec<ProviderCapability> {
            self.0.providers()
        }
        fn execute(
            &self,
            ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            let mut out = self.0.execute(ctx)?;
            let mut next = out.tools[0].clone();
            next.call_id = "next".into();
            out.tools.push(next);
            Ok(out)
        }
        fn start_turn(
            &self,
            ctx: ServerExecutionContext,
            sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            sink.complete_with_output(self.execute(ctx));
            self.1.send(sink).unwrap();
            Ok(ServerExecutionMode::Streaming)
        }
    }
    let (tx, rx) = mpsc::channel();
    let host = AgentSessionService::new(Arc::new(Queue(
        MockServerExecutor {
            calls: AtomicUsize::new(0),
            require_approval: true,
        },
        tx,
    )));
    let mut observer = run(host.handle("folder", submit("review")).unwrap());
    let sink = rx.recv().unwrap();
    let stale = observer.tools.clone();
    sink.retire_approvals(&["call-approval-1".into()]);
    let read = |observer: &mut DurableRun| {
        let Resp::Events { events } = host
            .handle(
                "folder",
                Req::PollEvents {
                    run_id: observer.id.clone(),
                    after_seq: observer.sequence,
                },
            )
            .unwrap()
        else {
            panic!("no events")
        };
        assert_eq!(events.len(), 1);
        assert!(apply_run_event(observer, &events[0]));
        project_durable_runs(std::slice::from_ref(observer), None)
    };
    let view = read(&mut observer);
    assert_eq!(view.approvals.len(), 1);
    assert_eq!(view.approvals[0].request_id, "next");
    let mut tool = observer.tools[0].clone();
    tool.state = "rejected".into();
    sink.emit(RunEventKind::ToolUpdated { tool });
    sink.retire_approvals(&["next".into()]);
    assert!(read(&mut observer).approvals.is_empty());
    assert_eq!(observer.tools[0].state, "rejected");
    // An old provider patch arriving after the reply cannot re-open either
    // the vanished standalone request or the rejected one.
    for tool in stale {
        assert!(!sink.emit(RunEventKind::ToolUpdated { tool }));
    }
    let mut fresh = observer.tools[0].clone();
    fresh.call_id = "fresh".into();
    fresh.state = "waiting".into();
    assert!(sink.emit(RunEventKind::ToolStarted { tool: fresh }));
    assert_eq!(read(&mut observer).approvals[0].request_id, "fresh");
}

#[test]
fn two_windows_allow_once() {
    race("b", true, None);
}
#[test]
fn conflicting_windows_cannot_reverse_a_decision() {
    race("b", false, None);
}
#[test]
fn lost_response_cannot_repeat_an_unknown_outcome() {
    race("a", true, Some(SessionPortError::outcome_unknown("lost")));
}
#[test]
fn explicit_rejection_before_dispatch_releases_the_claim() {
    race("b", true, Some(SessionPortError::unavailable("not sent")));
}

#[test]
fn stale_tool_from_another_window_does_not_reach_the_executor() {
    let host = AgentSessionService::new(Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: true,
    }));
    let id = run(host.handle("folder", submit("review")).unwrap()).id;
    assert_eq!(
        host.handle("folder", approve(&id, "stale", "a", true))
            .err()
            .map(|e| e.code),
        Some(SessionPortErrorCode::Conflict)
    );
    assert!(
        host.handle("folder", approve(&id, "call-approval-1", "b", false))
            .is_ok()
    );
}

#[test]
fn concurrent_same_request_has_one_receipt_and_cannot_change_intent() {
    let executor = Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let host = AgentSessionService::new(executor.clone());
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        let clients: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    run(host.handle("folder", submit("review")).unwrap()).id
                })
            })
            .collect();
        let ids: std::collections::HashSet<_> =
            clients.into_iter().map(|c| c.join().unwrap()).collect();
        assert_eq!(ids.len(), 1);
    });
    assert_eq!(
        host.handle("folder", submit("changed"))
            .err()
            .map(|e| e.code),
        Some(SessionPortErrorCode::Conflict)
    );
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
    assert!(host.handle("other", submit("changed")).is_ok());
    assert_eq!(executor.calls.load(Ordering::SeqCst), 2);
}
