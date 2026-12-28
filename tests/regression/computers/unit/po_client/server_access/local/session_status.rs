use super::super::control;
use super::*;
use po_contracts::agent::contract::session_status::{STATUSES_METHOD, ServerSessionState};
use serde_json::json;

fn observation() -> SessionStatusObservation {
    SessionStatusObservation {
        session_id: "remote".into(),
        workspace_root: "opaque".into(),
        owner_window_id: 1,
        state: ServerSessionState::Running,
        revision: 3,
        occurred_at: String::new(),
    }
}

fn pair(handler: control::Handler) -> (LocalServer, control::Peer) {
    let (left, right) = tokio::io::duplex(4096);
    let events: Events = Arc::new(|_, _| panic!("unexpected event"));
    let app = control::run_peer(left, vec![], handler.clone(), events.clone(), || {});
    let server = control::run_peer(right, vec![], handler, events, || {});
    (LocalServer(app), server)
}

#[tokio::test]
async fn disconnected_server_is_not_a_complete_empty_inventory() {
    let source = LocalServerStatuses::default();
    assert!(source.snapshot().await.is_none());
    let (peer, _server) = pair(Arc::new(|method, _| {
        Box::pin(async move {
            assert_eq!(method, STATUSES_METHOD);
            Ok(json!([]))
        })
    }));
    source.attach(peer);
    assert_eq!(source.snapshot().await, Some(Vec::new()));
    source.disconnect();
    assert!(source.snapshot().await.is_none());
}

#[tokio::test]
async fn in_flight_snapshot_and_queued_events_are_bound_to_one_socket() {
    let source = Arc::new(LocalServerStatuses::default());
    let mut events = source.subscribe();
    let old = source.events(Arc::new(|_, _| panic!("session updates must bypass UI")));
    old(STATUS_EVENT.into(), json!(observation()));
    assert!(events.try_recv().is_err());
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let (peer, _server) = pair({
        let started = started.clone();
        let release = release.clone();
        Arc::new(move |_, _| {
            let started = started.clone();
            let release = release.clone();
            Box::pin(async move {
                started.notify_one();
                release.notified().await;
                Ok(json!([observation()]))
            })
        })
    });
    source.attach(peer);
    old(STATUS_EVENT.into(), json!(observation()));
    let queued = events.try_recv().unwrap();
    assert!(source.current(&queued));
    let (snapshot, _) = tokio::join!(source.snapshot(), async {
        started.notified().await;
        assert!(source.disconnect());
        let (peer, server) = pair(Arc::new(|_, _| Box::pin(async { Ok(json!([])) })));
        source.attach(peer);
        old(STATUS_EVENT.into(), json!(observation()));
        assert!(events.try_recv().is_err());
        assert!(!source.current(&queued));
        let next = source.events(Arc::new(|_, _| panic!()));
        next(STATUS_EVENT.into(), json!(observation()));
        assert_eq!(events.try_recv().unwrap().observation, observation());
        release.notify_one();
        server
    });
    assert!(snapshot.is_none());
}
