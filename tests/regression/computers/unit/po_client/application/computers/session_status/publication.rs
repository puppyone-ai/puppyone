use super::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    let mut core = PublicationState::new();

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
    let mut core = PublicationState::default();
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
