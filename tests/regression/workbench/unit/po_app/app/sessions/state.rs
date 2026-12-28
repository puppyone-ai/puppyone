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
fn remote_chat_marks_only_reflect_activity_and_unread_messages() {
    use RemoteSessionState::*;
    for state in [Unknown, AppNotRunning, Finished, Closed] {
        assert_eq!(Mark::from_remote(Some(state), false), None);
        assert_eq!(Mark::from_remote(Some(state), true), Some(Mark::Unread));
    }
    for (state, mark) in [
        (NeedsApproval, Mark::Waiting),
        (NeedsAnswer, Mark::Waiting),
        (Running, Mark::Running),
        (Failed, Mark::Failed),
    ] {
        assert_eq!(Mark::from_remote(Some(state), false), Some(mark));
        assert_eq!(Mark::from_remote(Some(state), true), Some(mark));
    }
}

#[test]
fn opening_a_remote_chat_does_not_erase_its_directory_identity() {
    use crate::agent::contract::session_port::SessionSummary;
    use crate::app::sessions::{Library, Machine, follow_tab};
    use po_client::application::computers::session_status::RemoteSessionEntry;
    use po_client::application::computers::session_status::RemoteSessionState;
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
    library.reconcile_remote_server_sessions("studio", &[status], |_| false);
    let mut opening = tab(
        Some(ItemKind::Chat),
        Some(ItemStatus::Starting),
        false,
        false,
    );
    opening.root = Machine::remote_tab_root("studio", "notes");
    opening.retained = Some(RetainedItem::Chat {
        runtime: Default::default(),
        runtime_id: None,
        thread: Some("one".into()),
    });
    let follow = |library: &mut Library| {
        follow_tab(
            &mut library.cards[0].sessions[0],
            &mut opening.clone(),
            std::path::Path::new("/"),
            true,
        )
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
    use po_client::application::computers::session_status::RemoteSessionState::*;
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

fn chat_tab(thread: &str, title: &str) -> GlobalTab {
    let mut tab = tab(Some(ItemKind::Chat), Some(ItemStatus::Idle), false, false);
    tab.own_title = true;
    tab.title = title.into();
    tab.retained = Some(RetainedItem::Chat {
        thread: Some(thread.into()),
        runtime: "codex".into(),
        runtime_id: Some("codex".into()),
    });
    tab
}

#[test]
fn chat_title_survives_live_prompt_refresh_and_saved_layout_roundtrip() {
    use super::super::{Card, Library, Machine, Session, follow_tab, persistence};
    let home = PathBuf::new();
    let mut chat = Session::draft(None);
    let first = || chat_tab("thread-1", "讲解一下这个真空涨落是什么东西？");
    assert!(follow_tab(&mut chat, &mut first(), &home, true));
    assert_eq!(chat.title, first().title);
    assert!(chat.set_record_title("真空涨落的概念解析"));
    chat.sent_order = Some(9);
    let mut library = Library::default();
    let card = Card::of(Machine::Local, None, chat);
    let id = card.id.clone();
    library.insert_first(card);
    let mut restored = persistence::read_library(persistence::to_saved(&library).unwrap()).unwrap();
    let chat = &mut restored.card_mut(&id).unwrap().sessions[0];
    let before = chat.clone();
    for _ in 0..3 {
        let mut incoming = first();
        assert!(!follow_tab(chat, &mut incoming, &home, true));
        assert_eq!(chat.chat_title(), Some("真空涨落的概念解析"));
        assert_eq!(chat, &before);
        assert!(
            serde_json::to_value(&chat.saved).unwrap()["Chat"]
                .get("title")
                .is_none()
        );
    }
    let mut other = chat_tab("thread-2", "Another chat");
    assert!(follow_tab(chat, &mut other, &home, true));
    assert_eq!(chat.title, "Another chat");
    assert_eq!(chat.thread_id(), Some("thread-2"));
}

#[test]
fn chat_title_is_scoped_to_a_place_and_leaves_terminal_renames_live() {
    use super::super::{Session, follow_tab};
    let home = PathBuf::new();
    let mut session = Session::draft(None);
    follow_tab(&mut session, &mut chat_tab("same", "First"), &home, true);
    session.set_record_title("Summary");
    let mut moved = chat_tab("same", "Other folder");
    moved.root = PathBuf::from("/workspace");
    assert!(follow_tab(&mut session, &mut moved, &home, true));
    assert_eq!(session.title, "Other folder");
    let mut terminal = tab(
        Some(ItemKind::Terminal),
        Some(ItemStatus::Idle),
        false,
        false,
    );
    terminal.own_title = true;
    for label in ["Shell", "Build"] {
        terminal.title = label.into();
        terminal.retained = Some(RetainedItem::Terminal {
            title: label.into(),
            runtime: None,
        });
        assert!(follow_tab(&mut session, &mut terminal, &home, true));
        assert_eq!(session.title, label);
    }
}

#[test]
fn chat_title_fills_unnamed_records_and_preserves_binding_updates() {
    use super::super::{Session, follow_tab};
    po_provider_catalog::install();
    let home = PathBuf::new();
    let mut session = Session::draft(None);
    follow_tab(
        &mut session,
        &mut chat_tab("one", "Codex session"),
        &home,
        true,
    );
    follow_tab(
        &mut session,
        &mut chat_tab("one", "First question"),
        &home,
        true,
    );
    session.set_record_title("First question");
    assert_eq!(session.title, "First question");
    session.set_record_title("Summary");
    let mut verified = chat_tab("one", "First question");
    if let Some(RetainedItem::Chat { runtime_id, .. }) = &mut verified.retained {
        *runtime_id = Some("verified".into());
    }
    assert!(follow_tab(&mut session, &mut verified, &home, true));
    assert_eq!(session.title, "Summary");
    assert_eq!(session.saved, verified.retained);
}
