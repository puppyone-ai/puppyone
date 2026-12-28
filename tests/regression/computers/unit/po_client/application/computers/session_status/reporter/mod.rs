use super::super::StatusTransport;
use super::*;
use crate::server_access::{identity::Owner, local::LocalServerStatus};
use po_contracts::agent::contract::session_status::{REMOTE_CHANNEL_WINDOW_ID, ServerSessionState};

fn observation(id: &str) -> SessionStatusObservation {
    SessionStatusObservation {
        session_id: id.into(),
        workspace_root: "file".into(),
        owner_window_id: REMOTE_CHANNEL_WINDOW_ID,
        revision: 1,
        state: ServerSessionState::Running,
        occurred_at: String::new(),
    }
}

fn fixture() -> (Account, LocalServerStatus) {
    let (broker, _) = crate::cloud_access::account::responding_account_fixture(Arc::new(|_| {
        panic!("stale authorization must never reach the broker")
    }));
    let binding = broker.signed_in_binding().unwrap();
    let server = LocalServerStatus {
        device_id: Some("local".into()),
        deployment: Some(binding.environment.api().trim_end_matches('/').to_owned()),
        registered: Some(Owner {
            device_id: "local".into(),
            account_id: binding.user.clone(),
        }),
        ..Default::default()
    };
    ((broker, binding), server)
}

#[test]
fn a_complete_remote_projection_forgets_missing_and_closed_sessions() {
    let mut sessions = RemoteSessions::default();
    let mut local = observation("local");
    local.owner_window_id = 1;
    sessions.reconcile(&[local, observation("2"), observation("1")]);
    assert_eq!(
        sessions
            .list()
            .iter()
            .map(|s| s.session_id.clone())
            .collect::<Vec<_>>(),
        ["1", "2"]
    );
    assert!(!sessions.observe(&observation("1")));
    sessions.reconcile(&[observation("1")]);
    assert_eq!(sessions.list().len(), 1);
    let mut closed = observation("1");
    closed.state = ServerSessionState::Closed;
    assert!(sessions.observe(&closed));
    assert!(sessions.list().is_empty());
}

#[test]
fn a_registration_cannot_publish_for_a_different_account_or_device() {
    let (account, valid) = fixture();
    let (_sender, accounts) = watch::channel(Some(pinned(account)));
    let scope = SharedAgentScope::default();
    scope.sync_from_status(Some(&valid));
    assert!(Publication::capture(&accounts, &scope.subscribe()).is_some());
    let mut other = valid.clone();
    other.device_id = Some("some-other-device".into());
    scope.sync_from_status(Some(&other));
    assert!(Publication::capture(&accounts, &scope.subscribe()).is_none());
    let mut stale = valid;
    stale.active = Some(Owner {
        account_id: "other".into(),
        device_id: "local".into(),
    });
    scope.sync_from_status(Some(&stale));
    assert!(Publication::capture(&accounts, &scope.subscribe()).is_none());
}

#[tokio::test]
async fn a_grant_or_login_round_trip_cannot_reauthorize_an_old_snapshot() {
    let (account, server) = fixture();
    let (sender, mut accounts) = watch::channel(Some(pinned(account.clone())));
    let scope = SharedAgentScope::default();
    scope.sync_from_status(Some(&server));
    for replace_login in [false, true] {
        accounts.borrow_and_update();
        let owner = Publication::capture(&accounts, &scope.subscribe()).unwrap();
        let mut projection = RemoteSessions::default();
        projection.observe(&observation("s"));
        let view = SessionList {
            owner: Some(owner.clone()),
            sessions: projection.list(),
        };
        assert_eq!(view.current().len(), 1);
        if replace_login {
            sender.send_replace(None);
            sender.send_replace(Some(pinned(account.clone())));
        } else {
            scope.sync_from_status(None);
            scope.sync_from_status(Some(&server));
        }
        tokio::time::timeout(Duration::from_secs(2), owner.invalidated())
            .await
            .unwrap();
        assert!(!owner.current());
        assert!(view.current().is_empty());
        assert!(owner.send_snapshot("local", true, &[]).is_err());
        owner.heartbeat();
        owner.close();
    }
}
