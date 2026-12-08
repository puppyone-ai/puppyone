//! The one behaviour suite every [`AgentSessionPort`] implementation must
//! pass, whichever machine it reaches. A port joins by handing [`check_port`]
//! a fixture that builds fresh ports and says how its Agent runs turns.
//!
//! A turn's runs are followed by their cursor-ordered events
//! ([`AgentSessionPort::poll_events`]); the conversation the chat shows is
//! followed by the session's display feed ([`AgentSessionPort::read_display`]),
//! and every port serves it the same way.
use super::{
    AgentSessionPort, DisplayRead, DurableRun, DurableRunState, FollowedDisplay, InputPart,
    MachineCapabilities, RunEvent, SessionControlAction, SubmitTurn, apply_run_event,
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
    the_display_follows_a_turn_to_its_end(fixture);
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

/// Reads events until the run is terminal (or [`SETTLE`] passes), applying
/// them to `run` the way the session client does.
fn follow_events(port: &dyn AgentSessionPort, run: &mut DurableRun) -> Vec<RunEvent> {
    follow_until(port, run, |run| run.state.is_terminal())
}

/// Reads events until `done` holds for the run (or [`SETTLE`] passes).
fn follow_until(
    port: &dyn AgentSessionPort,
    run: &mut DurableRun,
    done: impl Fn(&DurableRun) -> bool,
) -> Vec<RunEvent> {
    let deadline = Instant::now() + SETTLE;
    let mut seen: Vec<RunEvent> = Vec::new();
    // A run the port already finished at submit still has its events to
    // read, so the cursor starts at the beginning and reads at least once.
    let mut cursor = 0;
    loop {
        let events = port.poll_events(&run.id, cursor).expect("poll_events");
        if events.is_empty() {
            if done(run) || Instant::now() >= deadline {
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
    let mut run = port
        .submit(turn("req-order", f.quick_prompt))
        .expect("submit");
    let events = follow_events(port.as_ref(), &mut run);
    assert_eq!(
        run.state,
        DurableRunState::Succeeded,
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
    let mut run = port
        .submit(turn("req-list", f.quick_prompt))
        .expect("submit");
    follow_events(port.as_ref(), &mut run);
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
        "{}: an endless turn is not over when it is sent",
        f.name
    );
    follow_until(port.as_ref(), &mut run, |run| {
        run.state == DurableRunState::Running
    });
    assert_eq!(
        run.state,
        DurableRunState::Running,
        "{}: an endless turn runs",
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

/// Reads the display of `session_id` into `followed` until `done` holds
/// (or [`SETTLE`] passes).
fn follow_display(
    port: &dyn AgentSessionPort,
    session_id: Option<&str>,
    followed: &mut FollowedDisplay,
    done: impl Fn(&FollowedDisplay) -> bool,
) {
    let deadline = Instant::now() + SETTLE;
    loop {
        let read = port
            .read_display(session_id, followed.revision)
            .expect("read_display");
        let changed = followed.apply(read);
        if done(followed) || Instant::now() >= deadline {
            break;
        }
        if !changed {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn the_display_follows_a_turn_to_its_end(f: &Fixture) {
    let port = (f.make)();
    let run = port
        .submit(turn("req-display", f.quick_prompt))
        .expect("submit");
    let session_id = Some(run.session_id.as_str()).filter(|id| !id.is_empty());
    let mut followed = FollowedDisplay::default();
    follow_display(port.as_ref(), session_id, &mut followed, |followed| {
        let display = &followed.display;
        display.running_turn().is_none()
            && display
                .messages
                .iter()
                .any(|m| m.role == "assistant" && !m.text.is_empty())
    });
    let display = &followed.display;
    assert!(
        display
            .messages
            .iter()
            .any(|m| m.role == "user" && m.text.contains(f.quick_prompt)),
        "{}: the display shows the prompt that was sent",
        f.name
    );
    assert!(
        display.running_turn().is_none(),
        "{}: the display shows the turn finished",
        f.name
    );
    assert!(
        matches!(
            port.read_display(session_id, followed.revision)
                .expect("read_display"),
            DisplayRead::Unchanged
        ),
        "{}: nothing new after the display's revision once the turn is over",
        f.name
    );
    let mut fresh = FollowedDisplay::default();
    fresh.apply(port.read_display(session_id, 0).expect("read_display"));
    assert_eq!(
        fresh.display, followed.display,
        "{}: a reader starting late reads the same display",
        f.name
    );
}
