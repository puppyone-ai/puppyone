use super::*;
use std::path::PathBuf;

fn tab(
    kind: Option<ItemKind>,
    status: Option<ItemStatus>,
    running: bool,
    waiting: bool,
) -> GlobalTab {
    GlobalTab {
        group: None,
        tab: 1,
        root: PathBuf::new(),
        launcher: kind.is_none(),
        kind,
        status,
        active: false,
        running,
        waiting,
        title: String::new(),
        own_title: false,
        icon_key: None,
        retained: None,
    }
}

#[test]
fn opening_a_remote_chat_does_not_erase_its_directory_identity() {
    use crate::app::sessions::{Library, Machine, follow_tab};
    use crate::agent::contract::session_port::SessionSummary;
    use crate::workspace::hosts::status_client::{RemoteSessionEntry, RemoteSessionState};
    let mut library = Library::default();
    let status = RemoteSessionEntry {
        device_id: "studio".into(),
        folder_id: "notes".into(),
        session_id: "one".into(),
        state: RemoteSessionState::Running,
        generation: 1,
        revision: 1,
        occurred_at: String::new(),
        title: None,
    };
    library.reconcile_remote_host_sessions("studio", &[status], |_| false);
    let mut opening = tab(Some(ItemKind::Chat), Some(ItemStatus::Starting), false, false);
    opening.root = Machine::remote_tab_root("studio", "notes");
    opening.retained = Some(RetainedItem::Chat {
        runtime: Default::default(),
        runtime_id: None,
        thread: Some("one".into()),
        title: "New chat".into(),
    });
    let follow = |library: &mut Library| {
        follow_tab(&mut library.cards[0].sessions[0], &opening, std::path::Path::new("/"), true)
    };
    follow(&mut library);
    assert!(library.cards[0].is_remote_placeholder());
    let row = SessionSummary {
        id: "one".into(),
        title: Some("Saved conversation".into()),
        provider_id: Some("codex".into()),
        ..Default::default()
    };
    assert!(library.merge_remote_history("studio", "notes", &[row]));
    follow(&mut library);
    assert_eq!(library.cards[0].title(), Some("Saved conversation"));
    assert!(matches!(&library.cards[0].sessions[0].saved,
        Some(RetainedItem::Chat { runtime_id: Some(id), .. }) if id == "codex"));
}

#[test]
fn an_agent_and_a_terminal_read_their_own_states() {
    use ItemStatus as S;
    let session = Some(ItemKind::Chat);
    let term = Some(ItemKind::Terminal);
    assert_eq!(
        State::of(&tab(None, None, false, false)),
        State::Agent(AgentState::Draft)
    );
    assert_eq!(
        State::of(&tab(session, Some(S::Running), true, false)),
        State::Agent(AgentState::Working)
    );
    assert_eq!(
        State::of(&tab(session, Some(S::Running), true, true)),
        State::Agent(AgentState::Waiting)
    );
    assert_eq!(
        State::of(&tab(session, Some(S::Error), false, false)),
        State::Agent(AgentState::Failed)
    );
    assert_eq!(
        State::of(&tab(session, Some(S::Idle), false, false)),
        State::Agent(AgentState::Idle)
    );
    assert_eq!(
        State::of(&tab(term, None, false, false)),
        State::Terminal(TerminalState::Starting)
    );
    // A live shell at its prompt is idle, not busy: it closes at once.
    let idle = State::of(&tab(term, Some(S::Running), false, false));
    assert_eq!(idle, State::Terminal(TerminalState::Idle));
    assert!(!idle.busy());
    let busy = State::of(&tab(term, Some(S::Running), true, false));
    assert_eq!(busy, State::Terminal(TerminalState::Busy));
    assert!(busy.busy());
    assert_eq!(
        State::of(&tab(term, Some(S::Exited), false, false)),
        State::Terminal(TerminalState::Exited)
    );
}

#[test]
fn a_consumed_remote_hint_cannot_restart_the_spinner_but_new_work_can() {
    use crate::workspace::hosts::status_client::RemoteSessionState::*;
    let done = Some((7, 42));
    for state in [Running, NeedsApproval, NeedsAnswer] {
        let hint = |version| RemoteObservation { version, state }.after(done);
        assert_eq!(hint((6, 400)), None);
        assert_eq!(hint((7, 42)), None);
        assert_eq!(hint((7, 43)), Some(state));
        assert_eq!(hint((8, 1)), Some(state));
    }
    assert_eq!(
        RemoteObservation {
            version: (7, 42),
            state: Failed
        }
        .after(done),
        Some(Failed)
    );
}

#[test]
fn marks_put_the_most_pressing_first() {
    let working = Some(State::Agent(AgentState::Working));
    assert_eq!(
        Mark::of(Some(State::Agent(AgentState::Waiting)), true),
        Some(Mark::Waiting)
    );
    assert_eq!(Mark::of(working, true), Some(Mark::Running));
    assert_eq!(
        Mark::of(Some(State::Terminal(TerminalState::Busy)), false),
        Some(Mark::Running)
    );
    assert_eq!(
        Mark::of(Some(State::Agent(AgentState::Failed)), true),
        Some(Mark::Failed)
    );
    assert_eq!(
        Mark::of(Some(State::Agent(AgentState::Idle)), true),
        Some(Mark::Unread)
    );
    assert_eq!(Mark::of(None, false), None);
    assert!(
        Mark::Waiting > Mark::Running
            && Mark::Running > Mark::Failed
            && Mark::Failed > Mark::Unread
    );
}
