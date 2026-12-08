//! The session client's parts that stand alone: History read from a port.
use super::history::PortHistory;
use crate::agent::contract::session_port::{
    AgentSessionPort, InputPart, MachineCapabilities, ProviderCapability, SessionPortError,
    SubmitTurn,
};
use crate::features::chat_session::ConversationHistorySource;
use crate::features::session_ports::{MemoryBackend, MemorySessionPort, MemoryTurnPayload};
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
