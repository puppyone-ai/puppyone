//! The one behaviour suite every [`AgentSessionPort`] implementation must
//! pass, whichever machine it reaches. A port joins by handing [`check_port`]
//! a fixture that builds fresh ports and says how its Agent runs turns.
//!
//! A turn is sent and controlled by its run (the receipt `submit` answers
//! with); the conversation is followed only through the session's display
//! feed ([`AgentSessionPort::read_display`]), the way the chat follows it.
use super::{
    AgentSessionPort, DisplayRead, DurableRun, FollowedDisplay, InputPart, MachineCapabilities,
    SessionControlAction, SubmitTurn,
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
    the_display_follows_a_turn_to_its_end(fixture);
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

/// The session `run` went to: the one its receipt names, or the one the
/// port answers for when it serves a single chat.
fn session_of(port: &dyn AgentSessionPort, run: &DurableRun) -> Option<String> {
    Some(run.session_id.clone())
        .filter(|id| !id.is_empty())
        .or_else(|| port.status(None).session_id)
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

/// The display shows a finished turn with an answer.
fn answered(followed: &FollowedDisplay) -> bool {
    let display = &followed.display;
    display.running_turn().is_none()
        && display
            .messages
            .iter()
            .any(|m| m.role == "assistant" && !m.text.is_empty())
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

fn the_display_follows_a_turn_to_its_end(f: &Fixture) {
    let port = (f.make)();
    let run = port
        .submit(turn("req-display", f.quick_prompt))
        .expect("submit");
    let session_id = Some(run.session_id.as_str()).filter(|id| !id.is_empty());
    let mut followed = FollowedDisplay::default();
    follow_display(port.as_ref(), session_id, &mut followed, answered);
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
        answered(&followed),
        "{}: the display shows the turn answered and finished",
        f.name
    );
    assert!(
        display
            .turns
            .last()
            .is_some_and(|t| t.status == "completed"),
        "{}: a quick turn completes on its own, got {:?}",
        f.name,
        display.turns.last().map(|t| t.status.clone())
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

fn a_finished_turn_is_listed_with_its_session(f: &Fixture) {
    let port = (f.make)();
    let run = port
        .submit(turn("req-list", f.quick_prompt))
        .expect("submit");
    let mut followed = FollowedDisplay::default();
    let session_id = Some(run.session_id.as_str()).filter(|id| !id.is_empty());
    follow_display(port.as_ref(), session_id, &mut followed, answered);
    let session = session_of(port.as_ref(), &run)
        .unwrap_or_else(|| panic!("{}: the turn went to a session", f.name));
    let sessions = port.list_sessions(20).expect("list_sessions");
    assert!(
        sessions.iter().any(|s| s.id == session),
        "{}: the turn's session is listed",
        f.name
    );
}

fn stop_settles_a_running_turn(f: &Fixture) {
    let port = (f.make)();
    let run = port
        .submit(turn("req-stop", f.endless_prompt))
        .expect("submit");
    assert!(
        !run.state.is_terminal(),
        "{}: an endless turn is not over when it is sent",
        f.name
    );
    let session_id = Some(run.session_id.as_str()).filter(|id| !id.is_empty());
    let mut followed = FollowedDisplay::default();
    follow_display(port.as_ref(), session_id, &mut followed, |followed| {
        followed.display.running_turn().is_some()
    });
    assert!(
        followed.display.running_turn().is_some(),
        "{}: an endless turn runs",
        f.name
    );
    port.control(&run.id, SessionControlAction::Stop)
        .expect("stop");
    follow_display(port.as_ref(), session_id, &mut followed, |followed| {
        followed.display.running_turn().is_none()
    });
    let last = followed.display.turns.last();
    assert!(
        followed.display.running_turn().is_none()
            && last.is_some_and(|t| t.status != "completed" && t.status != "running"),
        "{}: a stopped turn ends without completing, got {:?}",
        f.name,
        last.map(|t| t.status.clone())
    );
}
