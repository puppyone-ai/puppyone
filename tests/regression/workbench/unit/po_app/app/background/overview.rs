use super::*;
use core::prelude::v1::test;
use po_client::cloud_access::devices::status::RemoteDeviceStatuses;
use serde_json::json;

fn chat(card: &str, thread: Option<&str>, machine: Machine, mark: Mark) -> Chat {
    Chat {
        card: card.into(),
        machine,
        thread: thread.map(str::to_owned),
        title: format!("Title of {card}"),
        place: "Somewhere".into(),
        agent: Some("claude".into()),
        mark,
        updated_at_ms: 0,
    }
}

fn studio(reachable: bool) -> Device {
    Device {
        key: "studio".into(),
        machine: Machine::remote("studio"),
        name: "Studio".into(),
        system: None,
        note: None,
        reachable,
        chat: true,
        screen: true,
        files: true,
    }
}

#[test]
fn a_chat_open_in_two_windows_is_listed_once_as_the_busier_one_knows_it() {
    let remote = || Machine::remote("studio");
    let mut chats = vec![
        chat("a", Some("one"), Machine::Local, Mark::Unread),
        // Each window made a card of its own for the same conversation.
        chat("mine", Some("two"), remote(), Mark::Waiting),
        chat("draft", None, Machine::Local, Mark::Running),
    ];
    merge(
        &mut chats,
        vec![
            chat("a", Some("one"), Machine::Local, Mark::Running),
            chat("theirs", Some("two"), remote(), Mark::Unread),
            chat("other draft", None, Machine::Local, Mark::Running),
            // The same id on another computer is another conversation.
            chat("b", Some("one"), remote(), Mark::Unread),
        ],
    );
    let known: Vec<_> = chats.iter().map(|c| (c.card.as_str(), c.mark)).collect();
    assert_eq!(
        known,
        [
            ("a", Mark::Running),
            ("mine", Mark::Waiting),
            ("draft", Mark::Running),
            ("other draft", Mark::Running),
            ("b", Mark::Unread),
        ]
    );
}

#[test]
fn other_computers_still_report_with_every_window_closed() {
    let snapshot = |state: &str, revision: u64| -> Vec<RemoteDeviceStatuses> {
        serde_json::from_value(json!([{
            "id": "registration", "name": "Studio", "online": true,
            "sessions": [
                {"folder_id":"f", "session_id":"known", "state": state, "revision": revision,
                 "occurred_at":"2026-12-31T10:00:00Z"},
                {"folder_id":"f", "session_id":"new", "state":"needs_answer", "revision": 1},
                {"folder_id":"f", "session_id":"quiet", "state":"finished", "revision": 1},
            ],
        }]))
        .unwrap()
    };
    let mut store = RemoteStatusStore::new();
    store.reconcile_for_test(snapshot("running", 1));
    let last = Overview {
        chats: vec![chat(
            "card",
            Some("known"),
            Machine::remote("studio"),
            Mark::Unread,
        )],
        ..Default::default()
    };
    let read = |store: &RemoteStatusStore, reachable| {
        let mut chats = remote_chats(&last, &[studio(reachable)], store, |id| {
            assert_eq!(id, "registration");
            "STUDIO".into()
        });
        chats.sort_by(|a, b| a.thread.cmp(&b.thread));
        chats
    };
    let chats = read(&store, true);
    assert_eq!(chats.len(), 2, "one that ended long ago is not news");
    assert_eq!(chats[0].card, "card");
    assert_eq!(chats[0].title, "Title of card");
    assert_eq!(chats[0].agent.as_deref(), Some("claude"));
    assert_eq!(chats[0].place, "Studio");
    assert_eq!(chats[0].mark, Mark::Running);
    assert!(chats[0].updated_at_ms > 0);
    // The feed carries no titles.
    assert_eq!(chats[1].title, tr("hosts.agent.remoteSessionFallback"));
    assert_eq!(chats[1].mark, Mark::Waiting);
    assert_eq!(chats[1].id(), Some((Machine::remote("studio"), "new".into())));

    store.reconcile_for_test(snapshot("finished", 2));
    assert_eq!(read(&store, true)[0].mark, Mark::Unread);
    assert!(read(&store, false).is_empty(), "it cannot be opened now");
}

#[test]
fn another_account_sees_nothing_of_the_last_one() {
    let mut overview = Overview {
        chats: vec![
            chat("here", None, Machine::Local, Mark::Unread),
            chat("cloud", None, Machine::cloud("team"), Mark::Unread),
        ],
        devices: vec![studio(true)],
        phone: false,
    };
    forget_account(&mut overview);
    assert_eq!(overview.chats.len(), 1);
    assert_eq!(overview.chats[0].card, "here");
    assert!(overview.devices.is_empty());
}
