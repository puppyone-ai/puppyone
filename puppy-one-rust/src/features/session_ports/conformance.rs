//! The one behaviour suite every [`AgentSessionPort`] implementation must
//! pass, whichever machine it reaches. A port joins by handing [`check_port`]
//! a fixture that builds fresh ports and says how it runs turns.
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, DurableRunState, InputPart, MachineCapabilities, RunEvent,
    SessionControlAction, SubmitTurn, apply_run_event,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How a port under test is built and driven.
pub(super) struct Fixture {
    pub name: &'static str,
    /// A fresh port with no sessions.
    pub make: Box<dyn Fn() -> Arc<dyn AgentSessionPort>>,
    /// A prompt the port's Agent answers and finishes on its own.
    pub quick_prompt: &'static str,
    /// A prompt the port's Agent keeps working on until it is stopped.
    pub endless_prompt: &'static str,
}

/// Runs every check against `fixture`.
pub(super) fn check_port(fixture: &Fixture) {
    capabilities_are_stable(fixture);
    submit_is_idempotent_by_request_id(fixture);
    receipt_finds_a_submitted_turn(fixture);
    events_come_in_order_after_the_cursor(fixture);
    a_finished_turn_is_listed_with_its_session(fixture);
    stop_settles_a_running_turn(fixture);
}

fn turn(request_id: &str, prompt: &str) -> SubmitTurn {
    SubmitTurn {
        request_id: request_id.into(),
        parts: vec![InputPart::Text {
            text: prompt.into(),
        }],
        ..Default::default()
    }
}

/// Reads events until the run is terminal (or `timeout` passes), applying
/// them to `run` the way the session client does.
fn follow(port: &dyn AgentSessionPort, run: &mut DurableRun, timeout: Duration) -> Vec<RunEvent> {
    let deadline = Instant::now() + timeout;
    let mut seen: Vec<RunEvent> = Vec::new();
    // A run the port already finished at submit still has its events to
    // read, so the cursor starts at the beginning and reads at least once.
    let mut cursor = 0;
    loop {
        let events = port.poll_events(&run.id, cursor).expect("poll_events");
        if events.is_empty() {
            if run.state.is_terminal() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for event in events {
            cursor = cursor.max(event.seq);
            apply_run_event(run, &event);
            seen.push(event);
        }
    }
    seen
}

fn capabilities_are_stable(f: &Fixture) {
    let port = (f.make)();
    let caps: MachineCapabilities = port.capabilities();
    assert_eq!(
        caps,
        port.capabilities(),
        "{}: a port describes itself the same way every time it is asked",
        f.name
    );
}

fn submit_is_idempotent_by_request_id(f: &Fixture) {
    let port = (f.make)();
    let first = port.submit(turn("req-idem", f.quick_prompt)).expect("submit");
    let again = port
        .submit(turn("req-idem", f.quick_prompt))
        .expect("the same request id again");
    assert_eq!(
        first.id, again.id,
        "{}: one request id is one run, however often it is sent",
        f.name
    );
}

fn receipt_finds_a_submitted_turn(f: &Fixture) {
    let port = (f.make)();
    assert!(
        port.receipt("req-unknown").expect("receipt").is_none(),
        "{}: an unknown request has no receipt",
        f.name
    );
    let run = port.submit(turn("req-receipt", f.quick_prompt)).expect("submit");
    let found = port
        .receipt("req-receipt")
        .expect("receipt")
        .expect("a submitted request has a receipt");
    assert_eq!(found.id, run.id, "{}: the receipt names the same run", f.name);
}

fn events_come_in_order_after_the_cursor(f: &Fixture) {
    let port = (f.make)();
    let mut run = port.submit(turn("req-order", f.quick_prompt)).expect("submit");
    let events = follow(port.as_ref(), &mut run, Duration::from_secs(5));
    assert!(
        run.state.is_terminal(),
        "{}: a quick turn finishes on its own",
        f.name
    );
    for pair in events.windows(2) {
        assert!(
            pair[0].seq < pair[1].seq,
            "{}: events come strictly in order",
            f.name
        );
    }
    let last = events.last().map_or(0, |e| e.seq);
    assert!(
        port.poll_events(&run.id, last).expect("poll").is_empty(),
        "{}: nothing comes after the last event",
        f.name
    );
}

fn a_finished_turn_is_listed_with_its_session(f: &Fixture) {
    let port = (f.make)();
    let mut run = port.submit(turn("req-list", f.quick_prompt)).expect("submit");
    follow(port.as_ref(), &mut run, Duration::from_secs(5));
    let sessions = port.list_sessions(20).expect("list_sessions");
    let session = sessions
        .iter()
        .find(|s| s.id == run.session_id)
        .unwrap_or_else(|| panic!("{}: the turn's session is listed", f.name));
    let runs = port.get_runs(&session.id).expect("get_runs");
    assert!(
        runs.iter().any(|r| r.id == run.id),
        "{}: the session's runs include the turn",
        f.name
    );
}

fn stop_settles_a_running_turn(f: &Fixture) {
    let port = (f.make)();
    let mut run = port
        .submit(turn("req-stop", f.endless_prompt))
        .expect("submit");
    assert!(
        !run.state.is_terminal(),
        "{}: an endless turn is still running after submit",
        f.name
    );
    port.control(&run.id, SessionControlAction::Stop)
        .expect("stop");
    follow(port.as_ref(), &mut run, Duration::from_secs(5));
    assert!(
        run.state.is_terminal() && run.state != DurableRunState::Succeeded,
        "{}: a stopped turn ends without succeeding, got {:?}",
        f.name,
        run.state
    );
}

#[cfg(test)]
mod memory {
    use super::*;
    use crate::agent::contract::session_port::{RunEventKind, SessionPortError};
    use crate::features::session_ports::memory::{
        MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Answers at once, or keeps working on "endless" until stopped.
    #[derive(Default)]
    struct Agent {
        stopped: Arc<AtomicBool>,
    }

    impl MemoryBackend for Agent {
        fn execute_turn(&self, payload: MemoryTurnPayload) -> Result<String, SessionPortError> {
            Ok(format!("answer to {}", payload.prompt))
        }

        fn start_turn(
            &self,
            _run_id: &str,
            payload: MemoryTurnPayload,
            sink: MemoryRunSink,
        ) -> Result<MemoryExecutionMode, SessionPortError> {
            if payload.prompt != "endless" {
                sink.emit(RunEventKind::TextDelta {
                    delta: format!("answer to {}", payload.prompt),
                });
                sink.finish(DurableRunState::Succeeded, None);
                return Ok(MemoryExecutionMode::Completed);
            }
            let stopped = self.stopped.clone();
            std::thread::spawn(move || {
                sink.emit(RunEventKind::TextDelta {
                    delta: "working".into(),
                });
                while !stopped.load(Ordering::SeqCst) && !sink.is_terminal() {
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            Ok(MemoryExecutionMode::Streaming)
        }

        fn stop_run(&self, _run_id: &str) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn the_memory_port_passes_the_conformance_suite() {
        check_port(&Fixture {
            name: "memory",
            make: Box::new(|| {
                Arc::new(MemorySessionPort::new(
                    MachineCapabilities::local(vec![], true, false),
                    Arc::new(Agent::default()),
                ))
            }),
            quick_prompt: "hello",
            endless_prompt: "endless",
        });
    }
}
