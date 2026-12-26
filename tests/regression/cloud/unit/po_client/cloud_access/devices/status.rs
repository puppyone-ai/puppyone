use super::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[test]
fn only_outbound_operations_use_the_client_identity() {
    for scope in ["screen", "tunnel", "ssh-certificate", "statuses", "statuses-stream", "revoke-client"] {
        assert!(client_scope(scope));
    }
    for scope in ["session-status", "window-heartbeat", "pause-access", "resume-access", "revoke-access"] {
        assert!(!client_scope(scope));
    }
}

fn removal_binding(user: &str, epoch: u64) -> Binding {
    Binding {
        user: user.into(),
        instance: uuid::Uuid::new_v4(),
        epoch,
        environment: crate::cloud_access::account::model::Environment::new(
            "http://127.0.0.1:9/api/v1",
            "http://127.0.0.1:9",
        )
        .unwrap(),
    }
}

#[test]
fn a_removed_sign_in_sends_nothing_more_until_the_person_signs_in_again() {
    let user = uuid::Uuid::new_v4().to_string();
    let signed_in = removal_binding(&user, 7);
    assert!(!is_removed(&signed_in));

    // Ordinary failures do not stop this computer.
    note_caller_refusal(&signed_in, &AuthError::Http(403));
    note_caller_refusal(&signed_in, &AuthError::Unavailable);
    assert!(!is_removed(&signed_in));

    note_caller_refusal(&signed_in, &removed_error("session_revoked"));
    assert!(is_removed(&signed_in));
    assert_eq!(
        removal_code(&removed_error("device_revoked")),
        Some("device_revoked")
    );
    // Another sign-in (a new auth epoch) or another account is not affected.
    let mut renewed = signed_in.clone();
    renewed.epoch += 1;
    assert!(!is_removed(&renewed));
    assert!(!is_removed(&removal_binding(&user, 7)));
    assert!(!is_removed(&removal_binding("someone-else", 7)));
    let refused = remote_failure_code(&removed_error("session_revoked"));
    assert_eq!(refused, "computer_removed");
}

fn remote_failure_code(error: &AuthError) -> String {
    crate::cloud_access::authorization::auth_failure(error).code
}

#[test]
fn status_payload_serializes_only_opaque_ids_and_state() {
    let payload = SessionStatusPayload {
        folder_id: "cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(),
        session_id: "11111111-1111-4111-8111-111111111111".into(),
        state: RemoteSessionState::NeedsApproval,
        generation: 2,
        revision: 7,
        occurred_at: "2026-12-08T01:00:00Z".into(),
    };
    let obj = serde_json::to_value(&payload).unwrap();
    let keys: Vec<&str> = obj
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec![
            "folder_id",
            "session_id",
            "state",
            "generation",
            "revision",
            "occurred_at"
        ]
    );
    assert_eq!(obj["state"], "needs_approval");
}

#[test]
fn status_stream_reconciles_before_events_on_connect_and_reconnect() {
    // The HTTP transport delivers Connected inside block_on. The snapshot
    // request is synchronous and drives that same runtime again.
    let http = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut sink = status_stream_sink(
        || http.block_on(async { tx.send("snapshot").unwrap() }),
        |_| tx.send("device").is_ok(),
    );
    http.block_on(async {
        for _ in 0..2 {
            sink(StreamEvent::Connected).unwrap();
            sink(StreamEvent::Data(
                b"event: device\ndata: {\"device_id\":\"AA\",\"online\":true}\n\n",
            ))
            .unwrap();
        }
    });
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["snapshot", "device", "snapshot", "device"]
    );
}

#[test]
fn sse_parser_handles_chunked_status_device_and_keepalive_frames() {
    let mut parser = SseStatusParser::default();
    assert!(parser.push(b": connected\n\n").is_empty());
    assert!(
        parser
            .push(b"event: status\ndata: {\"device_id\":\"AA\",")
            .is_empty()
    );
    let batch = parser.push(
            b"\"folder_id\":\"BB\",\"session_id\":\"s1\",\"state\":\"needs_answer\",\"generation\":3,\"revision\":9,\"occurred_at\":\"2026-12-08T01:00:00Z\"}\n\n: keepalive\n\nevent: device\ndata: {\"device_id\":\"AA\",\"online\":true,\"window_online\":false,\"occurred_at\":\"2026-12-08T01:01:00Z\"}\n\n",
        );
    assert_eq!(
        batch,
        vec![
            ServerStatusStreamEvent::Status {
                device_id: "aa".into(),
                folder_id: "bb".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::NeedsAnswer,
                generation: 3,
                revision: 9,
                occurred_at: "2026-12-08T01:00:00Z".into(),
            },
            ServerStatusStreamEvent::Device {
                device_id: "aa".into(),
                online: true,
                window_online: Some(false),
                occurred_at: "2026-12-08T01:01:00Z".into(),
            },
        ]
    );
}

#[derive(Default)]
struct MockTransport {
    statuses: Mutex<Vec<(String, SessionStatusPayload)>>,
    snapshots: Mutex<Vec<(String, bool, Vec<SessionStatusPayload>)>>,
    fail_next: Mutex<bool>,
}

impl StatusTransport for MockTransport {
    fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String> {
        let mut fail = self.fail_next.lock().unwrap();
        if *fail {
            *fail = false;
            return Err("offline".into());
        }
        self.statuses
            .lock()
            .unwrap()
            .push((device_id.to_owned(), payload.clone()));
        Ok(())
    }

    fn send_snapshot(
        &self,
        device_id: &str,
        complete: bool,
        sessions: &[SessionStatusPayload],
    ) -> Result<(), String> {
        self.snapshots
            .lock()
            .unwrap()
            .push((device_id.to_owned(), complete, sessions.to_vec()));
        Ok(())
    }
}

#[test]
fn reporter_filters_unshared_and_home_dedups_streaming_and_recovers_with_snapshot() {
    let shared = PathBuf::from("/work/shared");
    let unshared = PathBuf::from("/work/private");
    let home = crate::platform::paths::home_dir();
    let resolve = |root: &Path| {
        if po_transport::agent_session::is_home_directory(root) {
            return None;
        }
        (root == shared).then(|| ("dev-1".into(), "folder-1".into()))
    };

    let transport = MockTransport::default();
    let mut core = StatusReporterCore::new();

    // 1. Unshared & $HOME sessions are never reported.
    assert!(!core.handle_observation(
        &LocalSessionObservation {
            session_id: "s-priv".into(),
            workspace_root: unshared.clone(),
            state: RemoteSessionState::Running,
            revision: 1,
            occurred_at: "2026-12-08T01:00:00Z".into(),
        },
        resolve,
        &transport,
    ));
    if !home.as_os_str().is_empty() {
        assert!(!core.handle_observation(
            &LocalSessionObservation {
                session_id: "s-home".into(),
                workspace_root: home.clone(),
                state: RemoteSessionState::Running,
                revision: 1,
                occurred_at: "2026-12-08T01:00:00Z".into(),
            },
            resolve,
            &transport,
        ));
    }
    assert!(transport.statuses.lock().unwrap().is_empty());

    // 2. Shared session transitions: Running -> Running (deduped!) -> NeedsApproval -> Finished -> Closed.
    assert!(core.handle_observation(
        &LocalSessionObservation {
            session_id: "s1".into(),
            workspace_root: shared.clone(),
            state: RemoteSessionState::Running,
            revision: 2,
            occurred_at: "2026-12-08T01:00:00Z".into(),
        },
        resolve,
        &transport,
    ));
    // Token-delta commit keeping Running state is NOT spammed over HTTP.
    assert!(!core.handle_observation(
        &LocalSessionObservation {
            session_id: "s1".into(),
            workspace_root: shared.clone(),
            state: RemoteSessionState::Running,
            revision: 3,
            occurred_at: "2026-12-08T01:00:01Z".into(),
        },
        resolve,
        &transport,
    ));
    assert!(core.handle_observation(
        &LocalSessionObservation {
            session_id: "s1".into(),
            workspace_root: shared.clone(),
            state: RemoteSessionState::NeedsApproval,
            revision: 7,
            occurred_at: "2026-12-08T01:00:02Z".into(),
        },
        resolve,
        &transport,
    ));
    // Simulate transient offline failure -> sets needs_snapshot.
    *transport.fail_next.lock().unwrap() = true;
    assert!(!core.handle_observation(
        &LocalSessionObservation {
            session_id: "s1".into(),
            workspace_root: shared.clone(),
            state: RemoteSessionState::Finished,
            revision: 9,
            occurred_at: "2026-12-08T01:00:03Z".into(),
        },
        resolve,
        &transport,
    ));
    assert!(core.needs_snapshot());

    // Reconnect triggers full complete=true snapshot containing ONLY shared sessions.
    assert!(core.send_full_snapshot(
        "dev-1",
        &[
            LocalSessionObservation {
                session_id: "s1".into(),
                workspace_root: shared.clone(),
                state: RemoteSessionState::Finished,
                revision: 9,
                occurred_at: "2026-12-08T01:00:03Z".into(),
            },
            LocalSessionObservation {
                session_id: "s-priv".into(),
                workspace_root: unshared,
                state: RemoteSessionState::Running,
                revision: 4,
                occurred_at: "2026-12-08T01:00:03Z".into(),
            },
        ],
        resolve,
        &transport,
    ));
    assert!(!core.needs_snapshot());
    let snaps = transport.snapshots.lock().unwrap();
    assert_eq!(snaps.len(), 1);
    assert!(snaps[0].1);
    assert_eq!(snaps[0].2.len(), 1);
    assert_eq!(snaps[0].2[0].session_id, "s1");
    assert_eq!(snaps[0].2[0].state, RemoteSessionState::Finished);
    assert_eq!(snaps[0].2[0].revision, 9);

    // Closing s1 sends Closed with strictly greater revision (10).
    assert!(core.handle_observation(
        &LocalSessionObservation {
            session_id: "s1".into(),
            workspace_root: shared.clone(),
            state: RemoteSessionState::Closed,
            revision: 10,
            occurred_at: "2026-12-08T01:00:04Z".into(),
        },
        resolve,
        &transport,
    ));
    let sent = transport.statuses.lock().unwrap();
    assert_eq!(sent.last().unwrap().1.state, RemoteSessionState::Closed);
    assert_eq!(sent.last().unwrap().1.revision, 10);
}

#[test]
fn unsharing_closes_the_last_reported_folder_once_and_recovers_a_lost_close() {
    let mut core = StatusReporterCore::default();
    let transport = MockTransport::default();
    let shared = |_: &Path| Some(("device".into(), "shared-folder".into()));
    let mut obs = LocalSessionObservation {
        session_id: "session".into(),
        workspace_root: "folder".into(),
        state: RemoteSessionState::Running,
        revision: 7,
        occurred_at: "2026-12-08T01:00:00Z".into(),
    };
    assert!(core.send_full_snapshot("device", std::slice::from_ref(&obs), shared, &transport));
    obs.revision = 3;
    for _ in 0..2 {
        assert!(!core.handle_observation(&obs, |_| None, &transport));
    }
    {
        let sent = transport.statuses.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let (device, closed) = &sent[0];
        assert_eq!(device, "device");
        assert_eq!(closed.folder_id, "shared-folder");
        assert_eq!(closed.state, RemoteSessionState::Closed);
        assert_eq!(closed.revision, 8);
    }
    assert!(!core.needs_snapshot());

    obs.revision = 9;
    assert!(core.handle_observation(&obs, shared, &transport));
    *transport.fail_next.lock().unwrap() = true;
    assert!(!core.handle_observation(&obs, |_| None, &transport));
    assert!(core.needs_snapshot());
    assert!(core.send_full_snapshot("device", &[obs], |_| None, &transport));
    assert!(!core.needs_snapshot());
    let snapshots = transport.snapshots.lock().unwrap();
    assert_eq!(snapshots[1], ("device".to_owned(), true, vec![]));
}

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
