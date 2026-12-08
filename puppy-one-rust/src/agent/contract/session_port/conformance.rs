//! The one behaviour suite every [`AgentSessionPort`] implementation must
//! pass, whichever machine it reaches. A port joins by handing [`check_port`]
//! a fixture that builds fresh ports and says how its Agent runs turns.
//!
//! A port that streams its runs as events ([`AgentSessionPort::poll_events`])
//! is followed by cursor; one that streams its whole state instead
//! ([`AgentSessionPort::live_snapshot`]) is followed through that snapshot
//! and its runs. Either way the same behaviours must hold.
use super::{
    AgentSessionPort, DurableRun, DurableRunState, InputPart, MachineCapabilities, RunEvent,
    SessionControlAction, SubmitTurn, apply_run_event,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a turn may take to settle.
const SETTLE: Duration = Duration::from_secs(5);

/// How a port under test is built and driven.
pub struct Fixture {
    pub name: &'static str,
    /// A fresh port with no sessions. Called on a thread other than the
    /// port's own.
    pub make: Box<dyn Fn() -> Arc<dyn AgentSessionPort>>,
    /// A prompt the port's Agent answers and finishes on its own.
    pub quick_prompt: &'static str,
    /// A prompt the port's Agent keeps working on until it is stopped.
    pub endless_prompt: &'static str,
}

/// Runs every check against `fixture`.
pub fn check_port(fixture: &Fixture) {
    capabilities_are_stable(fixture);
    submit_is_idempotent_by_request_id(fixture);
    receipt_finds_a_submitted_turn(fixture);
    a_quick_turn_finishes_and_its_events_come_in_order(fixture);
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

fn streams_state(port: &dyn AgentSessionPort) -> bool {
    port.live_snapshot().is_some()
}

/// Reads events until the run is terminal (or [`SETTLE`] passes), applying
/// them to `run` the way the session client does.
fn follow_events(port: &dyn AgentSessionPort, run: &mut DurableRun) -> Vec<RunEvent> {
    let deadline = Instant::now() + SETTLE;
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

/// The run of the session's turn sent with `prompt`, as the port lists it
/// once its streamed state settles (or [`SETTLE`] passes).
fn follow_state(port: &dyn AgentSessionPort, prompt: &str) -> Option<DurableRun> {
    let deadline = Instant::now() + SETTLE;
    loop {
        let live = port.live_snapshot().expect("a streamed state");
        let run = live.session_id.as_deref().and_then(|session| {
            port.get_runs(session)
                .expect("get_runs")
                .into_iter()
                .rev()
                .find(|r| r.prompt.contains(prompt))
        });
        let settled = !live.running && !live.submitting;
        if run
            .as_ref()
            .is_some_and(|r| r.state.is_terminal() && settled)
            || Instant::now() >= deadline
        {
            return run;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits until the port's streamed state shows a turn under way.
fn wait_running(port: &dyn AgentSessionPort) -> bool {
    let deadline = Instant::now() + SETTLE;
    while Instant::now() < deadline {
        if port.live_snapshot().is_some_and(|live| live.running) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Submits `prompt` and follows it until it settles.
fn send_and_follow(port: &dyn AgentSessionPort, request_id: &str, prompt: &str) -> DurableRun {
    let mut run = port.submit(turn(request_id, prompt)).expect("submit");
    if streams_state(port) {
        return follow_state(port, prompt).expect("the turn is listed");
    }
    follow_events(port, &mut run);
    run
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
    let first = port
        .submit(turn("req-idem", f.quick_prompt))
        .expect("submit");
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
    let run = port
        .submit(turn("req-receipt", f.quick_prompt))
        .expect("submit");
    let found = port
        .receipt("req-receipt")
        .expect("receipt")
        .expect("a submitted request has a receipt");
    assert_eq!(
        found.id, run.id,
        "{}: the receipt names the same run",
        f.name
    );
}

fn a_quick_turn_finishes_and_its_events_come_in_order(f: &Fixture) {
    let port = (f.make)();
    if streams_state(port.as_ref()) {
        let run = send_and_follow(port.as_ref(), "req-order", f.quick_prompt);
        assert_eq!(
            run.state,
            DurableRunState::Succeeded,
            "{}: a quick turn finishes on its own",
            f.name
        );
        return;
    }
    let mut run = port
        .submit(turn("req-order", f.quick_prompt))
        .expect("submit");
    let events = follow_events(port.as_ref(), &mut run);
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
    let run = send_and_follow(port.as_ref(), "req-list", f.quick_prompt);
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
    if streams_state(port.as_ref()) {
        assert!(
            wait_running(port.as_ref()),
            "{}: an endless turn runs",
            f.name
        );
        let session = port.live_snapshot().and_then(|l| l.session_id);
        port.control(
            session.as_deref().unwrap_or_default(),
            SessionControlAction::Stop,
        )
        .expect("stop");
        let run = follow_state(port.as_ref(), f.endless_prompt).expect("the turn is listed");
        assert!(
            run.state.is_terminal() && run.state != DurableRunState::Succeeded,
            "{}: a stopped turn ends without succeeding, got {:?}",
            f.name,
            run.state
        );
        return;
    }
    assert!(
        !run.state.is_terminal(),
        "{}: an endless turn is still running after submit",
        f.name
    );
    port.control(&run.id, SessionControlAction::Stop)
        .expect("stop");
    follow_events(port.as_ref(), &mut run);
    assert!(
        run.state.is_terminal() && run.state != DurableRunState::Succeeded,
        "{}: a stopped turn ends without succeeding, got {:?}",
        f.name,
        run.state
    );
}
