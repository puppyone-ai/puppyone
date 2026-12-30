//! The session client's parts that stand alone: History read from a port.
use super::history::PortHistory;
use crate::agent::contract::session_port::{
    AgentSessionPort, InputPart, MachineCapabilities, ProviderCapability, SessionPortError,
    SubmitTurn,
};
use crate::application::chat::ConversationHistorySource;
use crate::server_access::agent::{MemoryBackend, MemorySessionPort, MemoryTurnPayload};
use crate::wake::Wake;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Answers;

impl MemoryBackend for Answers {
    fn execute_turn(&self, payload: MemoryTurnPayload) -> Result<String, SessionPortError> {
        Ok(format!("answer to {}", payload.prompt))
    }

    fn stop_run(&self, _run_id: &str) -> Result<(), SessionPortError> {
        Ok(())
    }
}

fn provider(id: &str, name: &str) -> ProviderCapability {
    ProviderCapability {
        id: id.into(),
        display_name: name.into(),
        icon_key: Some(id.into()),
        ..ProviderCapability::default()
    }
}

#[test]
fn a_ports_history_lists_its_sessions_with_their_agents_and_follows_refresh() {
    let port = Arc::new(MemorySessionPort::new(
        MachineCapabilities::local(
            vec![
                provider("codex", "Codex"),
                provider("claude", "Claude Code"),
            ],
            true,
            false,
        ),
        Arc::new(Answers),
    ));
    let send = |request_id: &str, provider_id: &str, text: &str| {
        port.submit(SubmitTurn {
            request_id: request_id.into(),
            provider_id: Some(provider_id.into()),
            parts: vec![InputPart::Text { text: text.into() }],
            ..SubmitTurn::default()
        })
        .expect("submit")
    };
    send("r-1", "claude", "Plan the release");

    let history = PortHistory::new(port.clone(), "Workstation");
    let before = history.snapshot();
    assert!(
        !before.loaded && !before.loading,
        "nothing read before it is asked"
    );
    let (wake, changes) = Wake::channel();
    let stop_watching = history.watch(wake);

    let settled = |want: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = history.snapshot();
            if state.loaded && !state.loading && state.sessions.len() == want {
                return state;
            }
            assert!(Instant::now() < deadline, "the History settles: {state:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    history.activate();
    let state = settled(1);
    assert!(changes.try_recv().is_ok(), "watchers hear the read");
    let row = &state.sessions[0];
    assert_eq!(row.title, "Plan the release");
    assert_eq!(row.runtime_id.as_deref(), Some("claude"));
    let runtime = row.runtime.as_ref().expect("the row names its Agent");
    assert_eq!(runtime.display_name, "Claude Code");
    assert_eq!(runtime.icon_key.as_deref(), Some("claude"));
    assert_eq!(state.sources[0].0, "Workstation");
    assert_eq!(state.sources[0].1.status, "complete");
    assert_eq!(state.sources[0].1.coverage.as_deref(), Some("complete"));

    send("r-2", "codex", "Fix the flaky test");
    history.refresh();
    let state = settled(2);
    assert!(
        state
            .sessions
            .iter()
            .any(|s| s.title == "Fix the flaky test" && s.runtime_id.as_deref() == Some("codex"))
    );

    stop_watching();
    while changes.try_recv().is_ok() {}
    history.refresh();
    settled(2);
    assert!(
        changes.try_recv().is_err(),
        "a stopped watcher hears nothing"
    );
}

/// A memory machine whose `submit` waits until the test lets it answer, and
/// then accepts the turn or refuses it as told.
struct HeldPort {
    machine: MemorySessionPort,
    answer: std::sync::Mutex<std::sync::mpsc::Receiver<Option<SessionPortError>>>,
}

impl AgentSessionPort for HeldPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.machine.capabilities()
    }
    fn list_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<crate::agent::contract::session_port::SessionSummary>, SessionPortError> {
        self.machine.list_sessions(limit)
    }
    fn submit(
        &self,
        turn: SubmitTurn,
    ) -> Result<crate::agent::contract::session_port::DurableRun, SessionPortError> {
        let answer = self.answer.lock().unwrap().recv_timeout(Duration::from_secs(5));
        match answer {
            Ok(None) => self.machine.submit(turn),
            Ok(Some(refused)) => Err(refused),
            Err(_) => Err(SessionPortError::unavailable("the test never answered")),
        }
    }
    fn control(
        &self,
        run_id: &str,
        action: crate::agent::contract::session_port::SessionControlAction,
    ) -> Result<crate::agent::contract::session_port::DurableRun, SessionPortError> {
        self.machine.control(run_id, action)
    }
    fn status(&self, session_id: Option<&str>) -> crate::agent::contract::session_port::SessionStatus {
        self.machine.status(session_id)
    }
    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<crate::agent::contract::session_port::DisplayRead, SessionPortError> {
        self.machine.read_display(session_id, after_revision)
    }
}

fn held_chat() -> (
    super::UnifiedSessionController,
    std::sync::mpsc::Sender<Option<SessionPortError>>,
) {
    let (answer, answers) = std::sync::mpsc::channel();
    let port = Arc::new(HeldPort {
        machine: MemorySessionPort::new(
            MachineCapabilities::local(vec![provider("codex", "Codex")], true, false),
            Arc::new(Answers),
        ),
        answer: std::sync::Mutex::new(answers),
    });
    let (wake, _changes) = Wake::channel();
    (super::UnifiedSessionController::new(port, None, None, wake), answer)
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How many times the chat shows `text` as the person's message: in the
/// display, plus once more while it is still going out.
fn shown(client: &super::UnifiedSessionController, text: &str) -> usize {
    let (state, display) = client.snapshot_with_display();
    display
        .messages
        .iter()
        .filter(|m| m.role == "user" && m.text == text)
        .count()
        + usize::from(state.pending_prompt.as_deref() == Some(text))
}

#[test]
fn a_server_preview_retires_only_when_its_user_row_is_visible() {
    use crate::agent::contract::dto::{AgentProjection, Part, SubmissionIntent, TimelineRow};
    use crate::agent::contract::session_port::AgentControllerState;

    let mut state = super::UnifiedSessionState {
        submitting: true,
        pending_request_id: Some("request".into()),
        pending_prompt: Some("continue".into()),
        agent: Some(Box::new(AgentControllerState {
            pending_intent: Some(SubmissionIntent {
                id: "request".into(),
                references: vec![Default::default()],
                ..Default::default()
            }),
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut display = AgentProjection::default();
    display.parts.push(Arc::new(Part {
        id: "user".into(),
        kind: "user".into(),
        submission_id: Some("request".into()),
        ..Default::default()
    }));
    display.parts.push(Arc::new(Part {
        id: "other".into(),
        kind: "user".into(),
        text: "continue".into(),
        submission_id: Some("other".into()),
        ..Default::default()
    }));
    display.rows.push(Arc::new(TimelineRow {
        part_id: "other".into(),
        ..Default::default()
    }));
    state.reconcile_submission(&display);
    let preview = state.pending_transcript().unwrap();
    assert_eq!(preview.id, "request");
    assert_eq!(preview.references.len(), 1);
    assert_eq!(
        state.agent.as_ref().unwrap().pending_prompt.as_deref(),
        Some("continue")
    );

    display.rows.push(Arc::new(TimelineRow {
        part_id: "user".into(),
        ..Default::default()
    }));
    state.reconcile_submission(&display);
    assert!(state.submitting);
    assert!(state.pending_transcript().is_none());
    let agent = state.agent.unwrap();
    assert!(agent.pending_prompt.is_none() && agent.pending_intent.is_none());
}

#[test]
fn a_receipt_and_an_empty_turn_do_not_remove_a_legacy_preview() {
    use crate::agent::contract::dto::{AgentProjection, TranscriptMessage, Turn};

    let mut state = super::UnifiedSessionState {
        pending_request_id: Some("request".into()),
        pending_run_id: Some("run".into()),
        pending_prompt: Some("continue".into()),
        ..Default::default()
    };
    let mut display = AgentProjection::default();
    display.turns.push(Arc::new(Turn {
        id: "run".into(),
        ..Default::default()
    }));
    display.messages.push(Arc::new(TranscriptMessage {
        role: "assistant".into(),
        turn_id: Some("run".into()),
        submission_id: Some("request".into()),
        ..Default::default()
    }));
    assert_eq!(state.reconcile_submission(&display), None);
    assert!(state.pending_transcript().is_some());
    display.messages.push(Arc::new(TranscriptMessage {
        role: "user".into(),
        turn_id: Some("run".into()),
        ..Default::default()
    }));
    // A submission ID, when present, is stronger evidence than the run ID.
    Arc::make_mut(&mut display.messages[1]).submission_id = Some("different".into());
    assert_eq!(state.reconcile_submission(&display), None);
    assert!(state.pending_transcript().is_some());
    Arc::make_mut(&mut display.messages[1]).submission_id = None;
    assert_eq!(state.reconcile_submission(&display).as_deref(), Some("run"));
    assert!(state.pending_transcript().is_none());
}

/// The message shows the moment it is sent, before the machine answers, and
/// exactly once all the way until the machine's copy replaces it.
#[test]
fn a_sent_message_shows_at_once_and_only_once() {
    let (client, answer) = held_chat();
    client.set_draft("Plan the release".into());
    client.submit_draft().expect("sent");
    let state = client.snapshot();
    assert!(state.submitting);
    assert!(state.draft.is_empty());
    assert_eq!(shown(&client, "Plan the release"), 1, "shown before the receipt");

    answer.send(None).unwrap();
    wait_for("the machine's copy arrives", || {
        let count = shown(&client, "Plan the release");
        assert_eq!(count, 1, "the message must show exactly once throughout");
        let state = client.snapshot();
        count == 1 && !state.submitting && state.pending_prompt.is_none()
    });
    assert!(client.snapshot().error.is_none());
}

/// A refused turn comes back to the composer as it was written.
#[test]
fn a_refused_message_comes_back_to_the_composer() {
    let (client, answer) = held_chat();
    client.set_draft("Plan the release".into());
    client.submit_draft().expect("sent");
    answer
        .send(Some(SessionPortError::invalid_input("refused")))
        .unwrap();
    wait_for("the refusal arrives", || !client.snapshot().submitting);
    let state = client.snapshot();
    assert_eq!(state.draft, "Plan the release");
    let refused = state.failed_submission.unwrap().id;
    assert!(client.retry_refused("other").is_err());
    client.set_draft("My newer draft".into());
    assert!(client.retry_refused(&refused).is_err());
    assert_eq!(client.snapshot().draft, "My newer draft");
    assert!(state.pending_prompt.is_none());
    assert_eq!(shown(&client, "Plan the release"), 0);
    assert!(state.error.is_some());
}

/// A turn that may have reached the machine is not put back to be sent
/// again (it could run twice), and a draft written meanwhile is never
/// overwritten.
#[test]
fn a_message_that_may_have_arrived_is_not_offered_again() {
    let (client, answer) = held_chat();
    client.set_draft("Plan the release".into());
    client.submit_draft().expect("sent");
    answer
        .send(Some(SessionPortError::outcome_unknown("lost the reply")))
        .unwrap();
    wait_for("the answer arrives", || !client.snapshot().submitting);
    let state = client.snapshot();
    assert!(state.draft.is_empty());
    assert!(state.pending_prompt.is_none());
    assert_eq!(state.failed_submission.as_ref().unwrap().delivery, super::Delivery::Unknown);
    assert!(client.retry_refused(&state.failed_submission.as_ref().unwrap().id).is_err());
    assert_eq!(
        state.error.map(|e| e.code),
        Some(crate::agent::contract::session_port::SessionPortErrorCode::OutcomeUnknown)
    );

    client.set_draft("Plan the launch".into());
    client.submit_draft().expect("sent");
    client.set_draft("Something new".into());
    answer
        .send(Some(SessionPortError::invalid_input("refused")))
        .unwrap();
    wait_for("the refusal arrives", || !client.snapshot().submitting);
    assert_eq!(client.snapshot().draft, "Something new");
}

/// The quiet clock (when the chat last saw the session move) starts at the
/// send, stands still while nothing changes, and moves when the display
/// does.
#[test]
fn the_quiet_clock_moves_only_when_the_session_does() {
    let (client, answer) = held_chat();
    client.set_draft("Plan the release".into());
    let before_send = Instant::now();
    client.submit_draft().expect("sent");
    let sent = client.snapshot().last_progress_at.expect("the clock starts at the send");
    assert!(sent >= before_send);

    // The machine has not answered: nothing moves, however often the chat
    // looks.
    std::thread::sleep(Duration::from_millis(30));
    for _ in 0..3 {
        assert_eq!(client.snapshot().last_progress_at, Some(sent));
    }

    answer.send(None).unwrap();
    wait_for("the display shows the turn", || {
        client.snapshot().last_progress_at.is_some_and(|at| at > sent)
            && client.snapshot().pending_prompt.is_none()
    });
    let moved = client.snapshot().last_progress_at.unwrap();
    wait_for("the turn settles", || !client.snapshot().is_running);
    let settled = client.snapshot().last_progress_at.unwrap();
    assert!(settled >= moved);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(client.snapshot().last_progress_at, Some(settled));
}

#[test]
fn switching_machines_retires_the_pending_send_and_its_late_receipt() {
    let (client, answer) = held_chat();
    client.set_draft("On machine one".into());
    client.submit_draft().unwrap();
    let next = Arc::new(MemorySessionPort::new(
        MachineCapabilities::local(vec![provider("other", "Other")], true, false),
        Arc::new(Answers),
    ));
    let old = Arc::downgrade(&client.core.current_port());
    client.switch_port(next);
    let state = client.snapshot();
    assert!(!state.submitting && state.pending_prompt.is_none());
    assert!(state.last_progress_at.is_none());
    client.set_draft("On machine two".into());
    answer.send(None).unwrap();
    wait_for("first port released", || old.upgrade().is_none());
    let state = client.snapshot();
    assert!(state.session_id.is_none() && state.error.is_none());
    assert_eq!(state.draft, "On machine two");
}

#[test]
fn computer_lease_is_revoked_on_refusal_and_close_without_polluting_the_draft() {
    use crate::server_access::{
        execute::Target,
        connections::{ServerConnections, runtime},
    };
    use po_server_runtime::testing::{FOLDER, fake};
    let dir = tempfile::tempdir().unwrap();
    let servers = ServerConnections::new(fake(dir.path().to_owned()));
    let device = runtime().block_on(servers.catalog()).unwrap().remove(0);
    let (chat, answer) = held_chat();
    let send = || {
        chat.set_draft("compare @CNM".into());
        chat.submit_draft_with_computers(vec![super::ComputerSelection {
            intent: None,
            servers: servers.clone(),
            access: Target::resolve(&device, FOLDER).unwrap().into(),
            alias: "CNM".into(),
        }])
        .unwrap();
        wait_for("lease", || chat.core.computer.lock().unwrap().is_some());
        assert_eq!(
            chat.snapshot().pending_prompt.as_deref(),
            Some("compare @CNM")
        );
    };
    send();
    answer
        .send(Some(SessionPortError::unavailable("refused")))
        .unwrap();
    wait_for("refusal", || !chat.snapshot().submitting);
    assert!(chat.core.computer.lock().unwrap().is_none());
    assert_eq!(chat.snapshot().draft, "compare @CNM");
    send();
    chat.close();
    assert!(chat.core.computer.lock().unwrap().is_none());
    answer.send(None).unwrap();
}
