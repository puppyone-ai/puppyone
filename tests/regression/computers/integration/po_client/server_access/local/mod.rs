use super::*;
use crate::{
    application::computers::session_status::{SharedAgentScope, StatusReporter},
    cloud_access::account::responding_account_fixture,
    server_access::identity::Owner,
};
use po_contracts::agent::contract::session_status::{
    REMOTE_CHANNEL_WINDOW_ID, STATUS_EVENT, STATUSES_METHOD, ServerSessionState,
    SessionStatusObservation,
};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The elected window owns network publication. A second window still
/// reconciles live remote sessions via the same local control protocol.
#[tokio::test]
async fn standby_window_tracks_sessions_locally_and_clears_them_on_logout() {
    let temp = tempfile::tempdir().unwrap();
    let _elected = po_transport::profile::claim_reporter(temp.path())
        .unwrap()
        .unwrap();
    let (broker, _) = responding_account_fixture(Arc::new(|_| panic!("standby must not publish")));
    let binding = broker.signed_in_binding().unwrap();
    let scope = SharedAgentScope::default();
    let registration = LocalServerStatus {
        device_id: Some("local".into()),
        deployment: Some(binding.environment.api().trim_end_matches('/').to_owned()),
        registered: Some(Owner {
            account_id: binding.user.clone(),
            device_id: "local".into(),
        }),
        ..Default::default()
    };
    scope.sync_from_status(Some(&registration));
    let source = Arc::new(LocalServerStatuses::default());
    let mut observation = SessionStatusObservation {
        session_id: "remote".into(),
        workspace_root: "private path".into(),
        owner_window_id: REMOTE_CHANNEL_WINDOW_ID,
        state: ServerSessionState::Running,
        revision: 1,
        occurred_at: String::new(),
    };
    let rows = Arc::new(Mutex::new(json!([observation])));
    let (left, right) = tokio::io::duplex(8192);
    let events = source.events(Arc::new(|_, _| panic!("session received by view")));
    let app = control::run_peer(left, vec![], Arc::new(|_, _| panic!()), events, || {});
    let responses = rows.clone();
    let server = control::run_peer(
        right,
        vec![],
        Arc::new(move |name, _| {
            assert_eq!(name, STATUSES_METHOD);
            let value = responses.lock().unwrap().clone();
            Box::pin(async move { Ok(value) })
        }),
        Arc::new(|_, _| panic!()),
        || {},
    );
    source.attach(LocalServer(app));
    let (reporter, mut updates) = StatusReporter::start_at(
        source,
        &scope,
        Some((broker, binding)),
        temp.path().to_owned(),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        updates.changed().await.unwrap();
        assert_eq!(
            updates.borrow_and_update().current()[0].session_id,
            "remote"
        );
        *rows.lock().unwrap() = json!([]);
        reporter.request_snapshot();
        updates.changed().await.unwrap();
        assert!(updates.borrow_and_update().current().is_empty());
        server.emit(STATUS_EVENT, json!(observation));
        updates.changed().await.unwrap();
        assert_eq!(updates.borrow_and_update().current().len(), 1);
        observation.state = ServerSessionState::Closed;
        server.emit(STATUS_EVENT, json!(observation));
        updates.changed().await.unwrap();
        assert!(updates.borrow_and_update().current().is_empty());
        observation.state = ServerSessionState::Running;
        server.emit(STATUS_EVENT, json!(observation));
        updates.changed().await.unwrap();
        assert_eq!(updates.borrow_and_update().current().len(), 1);
        reporter.sync_account(None);
        assert!(
            updates.borrow().current().is_empty(),
            "queued data leaked after logout"
        );
        updates.changed().await.unwrap();
        assert!(updates.borrow_and_update().current().is_empty());
        reporter.shutdown().await;
    })
    .await
    .unwrap();
}
