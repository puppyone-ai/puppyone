use super::*;
use crate::cloud_access::devices::status::{
    parse_statuses_response, RemoteSessionStatus, SseStatusParser,
};
use serde_json::json;

#[test]
fn stale_reconnects_cannot_override_newer_status_or_replay_an_alert() {
    let mut store = RemoteStatusStore::new();
    let event = ServerStatusStreamEvent::Status {
        device_id: "Mac".into(),
        folder_id: "repo".into(),
        session_id: "SessionA".into(),
        state: RemoteSessionState::NeedsApproval,
        generation: 4,
        revision: 2,
        occurred_at: "2026-12-08T01:00:00Z".into(),
    };
    assert_eq!(store.apply_stream_event(None, event).len(), 1);
    let snapshot = |state: RemoteSessionState| {
        parse_statuses_response(&json!({"devices": [
            {"id": "MAC", "sessions": [{
                "folder_id": "REPO", "session_id": "SessionA", "state": state.as_str(),
                "generation": 3, "revision": 99
            }]},
            {"name": "incomplete device"}
        ]}))
        .unwrap()
    };
    let stale = snapshot(RemoteSessionState::Finished);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].id, "mac");
    assert_eq!(stale[0].sessions[0].folder_id, "repo");
    assert!(store.apply_reconcile(None, stale).is_empty());
    let session = store.session("mac", "SessionA").unwrap();
    assert_eq!(session.state, RemoteSessionState::NeedsApproval);
    assert!(!store.is_unread("mac", "SessionA"));

    for offline in [
        RemoteSessionState::Unknown,
        RemoteSessionState::AppNotRunning,
    ] {
        assert!(store.apply_reconcile(None, snapshot(offline)).is_empty());
        let session = store.session("mac", "SessionA").unwrap();
        assert_eq!(session.state, offline);
        assert_eq!((session.generation, session.revision), (4, 2));
        assert_eq!(session.occurred_at, "2026-12-08T01:00:00Z");
    }
}

#[test]
fn device_before_catalog_respects_mute_and_keeps_unread_until_seen() {
    let mut store = RemoteStatusStore::new();
    store.set_device_muted("Mac", true);
    let mut parser = SseStatusParser::default();
    let events = parser.push(b"event: device\ndata: {\"device_id\":\"MAC\",\"online\":true}\n\n");
    assert_eq!(events.len(), 1);
    for event in events {
        assert!(store.apply_stream_event(None, event).is_empty());
    }
    assert!(store.device("mac").unwrap().window_online);
    assert!(!store.device("mac").unwrap().inventory_loaded);
    assert!(store.is_device_muted("mac"));
    let status = |revision, state| ServerStatusStreamEvent::Status {
        device_id: "mac".into(),
        folder_id: "repo".into(),
        session_id: "task".into(),
        state,
        generation: 1,
        revision,
        occurred_at: String::new(),
    };
    assert!(
        store
            .apply_stream_event(None, status(1, RemoteSessionState::NeedsAnswer))
            .is_empty()
    );
    assert!(
        store
            .apply_stream_event(None, status(2, RemoteSessionState::Finished))
            .is_empty()
    );
    assert!(store.is_unread("MAC", "task"));
    let mut early = store.clone();
    assert!(early.bind_registration("mac", "stable"));
    assert_eq!(early.session("stable", "task").unwrap().device_id, "stable");
    assert!(!early.bind_registration("mac", "stable"));
    assert!(early.device("mac").is_none());
    assert_eq!(early.device("stable").unwrap().device_id, "stable");
    assert!(early.is_device_muted("stable"));
    assert!(early.is_unread("stable", "task"));
    assert!(early.session("stable", "task").is_some());
    store.mark_seen("Mac", "task");
    assert!(!store.is_unread("mac", "task"));
    store.set_device_muted("MAC", false);
    assert_eq!(
        store
            .apply_stream_event(None, status(3, RemoteSessionState::NeedsAnswer))
            .len(),
        1
    );
}

#[test]
fn remote_status_store_reconciles_by_revision_keeps_offline_unknown_and_respects_mute() {
    let mut store = RemoteStatusStore::new();
    // 1. Initial reconcile ignores own device and adds remote device A.
    let notes = store.apply_reconcile(
        Some("dev-self"),
        vec![
            RemoteDeviceStatuses {
                id: "dev-self".into(),
                name: "This Mac".into(),
                platform: "darwin".into(),
                state: "active".into(),
                online: true,
                window_online: true,
                last_seen_at: None,
                sessions: vec![RemoteSessionStatus {
                    folder_id: "f0".into(),
                    session_id: "own-s".into(),
                    state: RemoteSessionState::NeedsApproval,
                    generation: 1,
                    revision: 1,
                    occurred_at: "2026-12-08T01:00:00Z".into(),
                    updated_at: String::new(),
                }],
            },
            RemoteDeviceStatuses {
                id: "dev-a".into(),
                name: "Mac Studio".into(),
                platform: "darwin".into(),
                state: "active".into(),
                online: true,
                window_online: true,
                last_seen_at: None,
                sessions: vec![RemoteSessionStatus {
                    folder_id: "f-a".into(),
                    session_id: "s1".into(),
                    state: RemoteSessionState::Running,
                    generation: 1,
                    revision: 120,
                    occurred_at: "2026-12-08T01:00:00Z".into(),
                    updated_at: String::new(),
                }],
            },
        ],
    );
    assert!(notes.is_empty());
    assert!(store.device("dev-self").is_none());
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::Running
    );

    // Merge Channel 1 title without touching state/revision.
    assert!(store.merge_titles("dev-a", &[("s1".into(), "Fix auth bug".into())]));
    assert_eq!(
        store.session("dev-a", "s1").unwrap().title.as_deref(),
        Some("Fix auth bug")
    );

    // 2. Stale SSE frame (same generation 1, revision 119 < 120) is ignored.
    let stale = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Status {
            device_id: "dev-a".into(),
            folder_id: "f-a".into(),
            session_id: "s1".into(),
            state: RemoteSessionState::Finished,
            generation: 1,
            revision: 119,
            occurred_at: "2026-12-08T00:59:00Z".into(),
        },
    );
    assert!(stale.is_empty());
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::Running
    );

    // 3. Machine A restarts -> generation 1 -> 2 while revision resets 120 -> 2!
    // Lexicographic (2, 2) > (1, 120) MUST apply and emit NeedsApproval notification.
    let apr = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Status {
            device_id: "dev-a".into(),
            folder_id: "f-a".into(),
            session_id: "s1".into(),
            state: RemoteSessionState::NeedsApproval,
            generation: 2,
            revision: 2,
            occurred_at: "2026-12-08T01:01:00Z".into(),
        },
    );
    assert_eq!(apr.len(), 1);
    assert_eq!(apr[0].state, RemoteSessionState::NeedsApproval);
    assert_eq!(apr[0].title.as_deref(), Some("Fix auth bug"));

    // Delayed old-generation frame (gen=1, rev=999) MUST be ignored!
    let old_gen = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Status {
            device_id: "dev-a".into(),
            folder_id: "f-a".into(),
            session_id: "s1".into(),
            state: RemoteSessionState::Running,
            generation: 1,
            revision: 999,
            occurred_at: "2026-12-08T01:01:30Z".into(),
        },
    );
    assert!(old_gen.is_empty());
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::NeedsApproval
    );

    // 4. Finished marks unread ONLY (no OS notification).
    let done = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Status {
            device_id: "dev-a".into(),
            folder_id: "f-a".into(),
            session_id: "s1".into(),
            state: RemoteSessionState::Finished,
            generation: 2,
            revision: 3,
            occurred_at: "2026-12-08T01:02:00Z".into(),
        },
    );
    assert!(done.is_empty());
    assert!(store.is_unread("dev-a", "s1"));

    // 5a. Window closed while Host remains online -> AppNotRunning WITHOUT deleting session!
    let win_closed = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Device {
            device_id: "dev-a".into(),
            online: true,
            window_online: Some(false),
            occurred_at: "2026-12-08T01:02:30Z".into(),
        },
    );
    assert!(win_closed.is_empty());
    assert!(store.device("dev-a").unwrap().online);
    assert!(!store.device("dev-a").unwrap().window_online);
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::AppNotRunning
    );

    // 5b. Host offline flips session to Unknown WITHOUT deleting it.
    let offline = store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Device {
            device_id: "dev-a".into(),
            online: false,
            window_online: None,
            occurred_at: "2026-12-08T01:03:00Z".into(),
        },
    );
    assert!(offline.is_empty());
    assert!(!store.device("dev-a").unwrap().online);
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::Unknown
    );
    assert_eq!(store.session("dev-a", "s1").unwrap().revision, 3);

    // 6. Muting dev-a suppresses NeedsAnswer notifications on reconnect.
    assert!(store.toggle_device_muted("dev-a"));
    let recon = store.apply_reconcile(
        Some("dev-self"),
        vec![RemoteDeviceStatuses {
            id: "dev-a".into(),
            name: "Mac Studio".into(),
            platform: "darwin".into(),
            state: "active".into(),
            online: true,
            window_online: true,
            last_seen_at: None,
            sessions: vec![RemoteSessionStatus {
                folder_id: "f-a".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::NeedsAnswer,
                generation: 2,
                revision: 4,
                occurred_at: "2026-12-08T01:05:00Z".into(),
                updated_at: String::new(),
            }],
        }],
    );
    assert!(
        recon.is_empty(),
        "muted device must not fire OS notifications"
    );
    assert_eq!(
        store.session("dev-a", "s1").unwrap().state,
        RemoteSessionState::NeedsAnswer
    );

    // 7. Closed removes the session and clears unread.
    store.apply_stream_event(
        Some("dev-self"),
        ServerStatusStreamEvent::Status {
            device_id: "dev-a".into(),
            folder_id: "f-a".into(),
            session_id: "s1".into(),
            state: RemoteSessionState::Closed,
            generation: 2,
            revision: 5,
            occurred_at: "2026-12-08T01:06:00Z".into(),
        },
    );
    assert!(store.session("dev-a", "s1").is_none());
    assert!(!store.is_unread("dev-a", "s1"));
}

#[test]
fn late_identity_resolution_drops_only_the_loopback_and_its_unread_status() {
    let mut store = RemoteStatusStore::new();
    for device in ["here", "away"] {
        for (revision, state) in [
            (1, RemoteSessionState::Running),
            (2, RemoteSessionState::Finished),
        ] {
            store.apply_stream_event(
                None,
                ServerStatusStreamEvent::Status {
                    device_id: device.into(),
                    folder_id: "folder".into(),
                    session_id: "same-session".into(),
                    state,
                    generation: 1,
                    revision,
                    occurred_at: String::new(),
                },
            );
        }
        assert!(store.is_unread(device, "same-session"));
    }
    assert!(store.remove_device("HERE"));
    assert!(!store.remove_device("here"));
    assert!(!store.is_unread("here", "same-session"));
    assert!(store.is_unread("away", "same-session"));
    assert!(store.device("away").is_some());
}

#[test]
fn only_a_valid_sessions_array_can_replace_the_inventory() {
    let mut store = RemoteStatusStore::new();
    for device in [
        json!({"id": "mac"}),
        json!({"id": "mac", "sessions": [null]}),
    ] {
        assert!(parse_statuses_response(&json!({"devices": [device]})).is_none());
    }
    let empty = parse_statuses_response(&json!({"devices": [{"id": "mac", "sessions": []}]}));
    store.apply_reconcile(None, empty.unwrap());
    assert!(store.device("mac").unwrap().inventory_loaded);
}

#[test]
fn status_registration_and_stable_device_keys_are_case_insensitive() {
    let mut store = RemoteStatusStore::new();
    let mut parser = SseStatusParser::default();
    for event in parser.push(b"event: device\ndata: {\"device_id\":\"ALIAS\",\"online\":true}\n\n")
    {
        store.apply_stream_event(None, event);
    }
    store.set_device_muted("alias", true);
    assert!(store.bind_registration("Alias", "DEVICE"));
    assert!(store.device("alias").is_none());
    assert!(store.device("device").is_some());
    assert!(store.is_device_muted("device"));
}

#[test]
fn clearing_a_login_forgets_device_notification_choices() {
    let mut store = RemoteStatusStore::new();
    store.set_device_muted("mac", true);
    store.clear();
    assert!(!store.is_device_muted("MAC"));
}

#[test]
fn remapping_an_alias_does_not_resurrect_a_session_from_an_old_inventory() {
    let mut store = RemoteStatusStore::new();
    for (id, sid) in [("alias", "old"), ("canonical", "current")] {
        for (revision, state) in [
            (1, RemoteSessionState::Running),
            (2, RemoteSessionState::Finished),
        ] {
            store.apply_stream_event(
                None,
                ServerStatusStreamEvent::Status {
                    device_id: id.into(),
                    folder_id: "folder".into(),
                    session_id: sid.into(),
                    state,
                    generation: 1,
                    revision,
                    occurred_at: String::new(),
                },
            );
        }
    }
    assert!(store.is_unread("alias", "old"));
    assert!(store.bind_registration("alias", "canonical"));
    assert!(!store.is_unread("alias", "old"));
    assert!(!store.is_unread("canonical", "old"));
    assert!(store.session("canonical", "current").is_some());
    assert!(store.is_unread("canonical", "current"));
}
