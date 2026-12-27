use super::super::testing::{FOLDER, fake};
use super::*;
use crate::cloud_access::{
    authorization::{auth_failure, caller_failure},
    account::Error as AuthError,
};
use serde_json::json;

#[tokio::test]
async fn passive_reads_and_dials_use_the_injected_inventory_and_obey_retirement() {
    fn refuse(_: &dyn AccessGateway) -> Result<Vec<Device>, ServerError> {
        Err(ServerError::new("access_denied"))
    }
    let dir = tempfile::tempdir().unwrap();
    let servers = ServerConnections::scoped(fake(dir.path().to_owned()), Cancellation::default(), refuse);
    assert_eq!(servers.inventory().await.unwrap_err().code, "access_denied");
    assert_eq!(servers.catalog().await.unwrap_err().code, "access_denied");
    assert_eq!(servers.access(FOLDER).await.err().unwrap().code, "access_denied");
    servers.retire();
    assert_eq!(servers.catalog().await.unwrap_err().code, "cancelled");
}

#[test]
fn old_and_new_catalogs_keep_same_name_paths_separate_without_implicit_home_access() {
    use super::super::testing::DEVICE;
    let second = "81470e89-f28e-46de-a978-60e7b9938c64";
    let mut catalog = serde_json::json!({"devices": [{
        "id": DEVICE, "name": "CNM", "platform": "windows", "state": "active", "online": true,
        "folders": [
            {"id": FOLDER, "name": "site", "state": "active", "capabilities": ["folder.read"]},
            {"id": second, "name": "site", "state": "active",
                "capabilities": ["folder.read", "folder.write", "folder.agent"]}
        ]
    }]});
    let legacy = parse_catalog(&catalog).unwrap();
    catalog["devices"][0]["sharing_scope"] = serde_json::json!("folders");
    assert_eq!(legacy, parse_catalog(&catalog).unwrap());
    catalog["devices"][0]["sharing_scope"] = serde_json::json!("unknown");
    let device = parse_catalog(&catalog).unwrap().pop().unwrap();
    assert!(device.entry_project(None).is_none());
    let first = device.entry_project(Some(FOLDER)).unwrap();
    let other = device.entry_project(Some(second)).unwrap();
    assert_ne!(device.path_label(first), device.path_label(other));
    assert!(!first.agent() && other.agent());
    assert!(
        device
            .resolve_folder(Some("site"), Capability::Read)
            .is_none()
    );
    assert!(
        device
            .resolve_folder(Some("~"), Capability::Agent)
            .is_none()
    );
    let mut offline = device.clone();
    offline.online = false;
    assert_eq!(offline.shared_paths().count(), 2);
    assert!(offline.entry_project(Some(second)).is_none());
    assert!(
        offline
            .resolve_folder(Some(second), Capability::Agent)
            .is_none()
    );
}

#[test]
fn a_folder_cannot_change_devices_on_reconnect_or_cross_channels() {
    use super::super::testing::DEVICE;
    let other = "81470e89-f28e-46de-a978-60e7b9938c64";
    let temp = tempfile::tempdir().unwrap();
    let cloud = fake(temp.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    servers.bind_folder(other, FOLDER).unwrap();
    servers
        .bind_folder(&other.to_uppercase(), &FOLDER.to_uppercase())
        .unwrap();
    assert!(servers.bind_folder(DEVICE, FOLDER).is_err());
    assert!(runtime().block_on(servers.access(FOLDER)).is_err());
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let fresh = ServerConnections::new(cloud);
    runtime().block_on(fresh.access(FOLDER)).unwrap();
    assert!(fresh.bind_folder(other, FOLDER).is_err());
    fresh.close(FOLDER);
    assert!(fresh.bind_folder(other, FOLDER).is_err());
}

/// Opening a folder on another computer end to end, in memory: catalog,
/// certificate, tunnel and SSH; one connection serves every request, and
/// an offline computer or a refused tunnel says why.
#[test]
fn a_folder_on_another_computer_opens_through_the_cloud_tunnel() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let cloud = fake(root.clone());
    let servers = ServerConnections::new(cloud.clone());
    runtime().block_on(async {
        let devices = servers.catalog().await.unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(
            devices[0].folders[0].capabilities,
            [
                Capability::Read,
                Capability::Write,
                Capability::Shell,
                Capability::Git
            ]
        );
        assert!(devices[0].folders[0].writable());
        // Git rides the files channel as named operations.
        let status = servers
            .request(
                FOLDER,
                &Request::Git(super::super::protocol::GitRequest {
                    op: "status".into(),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        assert_eq!(status["isRepo"], false);
        let read = servers
            .request(
                FOLDER,
                &Request::Read {
                    path: "note.md".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(read["content_base64"], "aGVsbG8=");
        servers
            .request(
                FOLDER,
                &Request::Write {
                    path: "new.md".into(),
                    content_base64: "aGk=".into(),
                    expected_revision: Some(None),
                },
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("new.md")).unwrap(), "hi");
        assert_eq!(
            *cloud.tunnels.lock().unwrap(),
            [format!(
                "wss://api.puppyone.ai/api/v1/hosts/folders/{FOLDER}/tunnel"
            )]
        );
        servers.close(FOLDER);
        *cloud.online.lock().unwrap() = false;
        let offline = servers
            .request(
                FOLDER,
                &Request::List {
                    path: String::new(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(offline.code, "device_offline");
        *cloud.online.lock().unwrap() = true;
        *cloud.refuse.lock().unwrap() = Some("device_busy");
        let busy = servers
            .request(
                FOLDER,
                &Request::List {
                    path: String::new(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!((busy.code.as_str(), busy.status), ("device_busy", 503));
        assert!(servers.access("../etc").await.is_err());
    });
}

#[test]
fn caller_setup_failure_does_not_revoke_a_folder_or_retry_the_read() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RefusingCaller(AtomicUsize);
    impl AccessGateway for RefusingCaller {
        fn catalog(&self) -> Result<Value, ServerError> {
            Ok(serde_json::json!({"devices": [{
                "id": super::super::testing::DEVICE, "name": "Windows", "platform": "win32",
                "state": "active", "online": true, "folders": [{
                    "id": FOLDER, "name": "Home", "is_home": true, "state": "active",
                    "capabilities": ["folder.read"]
                }]
            }]}))
        }
        fn certificate(&self, _: &str, _: &str) -> Result<Value, ServerError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(caller_failure(AuthError::Unavailable))
        }
        fn revoke(&self, _: &str) -> Result<Value, ServerError> {
            unreachable!()
        }
        fn tunnel(
            &self,
            _: &TunnelTarget,
            _: Option<&str>,
        ) -> Result<Box<dyn Socket>, ServerError> {
            unreachable!()
        }
    }

    let cloud = Arc::new(RefusingCaller(AtomicUsize::new(0)));
    let servers = ServerConnections::new(cloud.clone());
    let error = runtime()
        .block_on(servers.request(
            FOLDER,
            &Request::List {
                path: String::new(),
            },
        ))
        .unwrap_err();
    assert_eq!(error.code, "caller_network");
    assert_eq!(cloud.0.load(Ordering::SeqCst), 1);
    assert_eq!(caller_failure(AuthError::Http(403)).code, "caller_registration");
    assert_eq!(caller_failure(AuthError::SecureStorage).code, "caller_identity");
    assert_eq!(caller_failure(AuthError::Expired).code, "caller_session");
    assert_eq!(auth_failure(&AuthError::Http(403)).code, "folder_unavailable");
}

/// A read survives a lost connection (it is asked again on a new one);
/// a write is sent exactly once. A definite denial ends a watch.
#[test]
fn a_read_survives_a_lost_connection_and_a_write_is_sent_once() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let cloud = fake(root.clone());
    let servers = ServerConnections::new(cloud.clone());
    runtime().block_on(async {
        *cloud.lose.lock().unwrap() = 2;
        let read = servers
            .request(
                FOLDER,
                &Request::Read {
                    path: "note.md".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(read["content_base64"], "aGVsbG8=");
        assert_eq!(cloud.tunnels.lock().unwrap().len(), 3);
        servers.close(FOLDER);
        cloud.tunnels.lock().unwrap().clear();
        *cloud.lose.lock().unwrap() = 1;
        let lost = servers
            .request(
                FOLDER,
                &Request::Write {
                    path: "new.md".into(),
                    content_base64: "aGk=".into(),
                    expected_revision: Some(None),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            (lost.code.as_str(), lost.status),
            ("network_unavailable", 0)
        );
        assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
        assert!(!root.join("new.md").exists());
    });
    // A denial ends the watch for good.
    *cloud.refuse.lock().unwrap() = Some("folder_unavailable");
    let events = Mutex::new(Vec::new());
    runtime().block_on(servers.watch(FOLDER, |event| {
        events.lock().unwrap().push(event);
        true
    }));
    let events = events.into_inner().unwrap();
    assert!(
        matches!(events.as_slice(), [FolderEvent::Unavailable(error)] if error.code == "folder_unavailable"),
        "{events:?}"
    );
}

/// A watch reports changes, and after the computer was out of reach it
/// asks for a rescan; an unshared folder ends it.
#[test]
fn a_remote_watch_reports_changes_and_rescans_after_an_outage() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let cloud = fake(root.clone());
    let servers = ServerConnections::new(cloud.clone());
    let (events, received) = std::sync::mpsc::channel();
    let watcher = servers.clone();
    runtime().spawn(async move {
        watcher
            .watch(FOLDER, move |event| events.send(event).is_ok())
            .await
    });
    // The host begins every watch with a rescan.
    let first = received.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        matches!(first, FolderEvent::Change { reset: true, .. }),
        "{first:?}"
    );
    std::fs::write(root.join("changed.md"), "x").unwrap();
    // The change itself, or a rescan that covers it.
    let changed = received.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        matches!(&changed, FolderEvent::Change { paths, reset } if *reset || paths.iter().any(|p| p == "changed.md")),
        "{changed:?}"
    );
    servers.close(FOLDER);
    let mut seen = Vec::new();
    while let Ok(event) = received.recv_timeout(Duration::from_secs(10)) {
        let reset = event
            == FolderEvent::Change {
                paths: vec![],
                reset: true,
            };
        seen.push(event);
        if reset {
            break;
        }
    }
    assert!(
        matches!(seen.first(), Some(FolderEvent::Offline(_))),
        "{seen:?}"
    );
    assert!(
        matches!(seen.last(), Some(FolderEvent::Change { reset: true, .. })),
        "{seen:?}"
    );
}

#[test]
fn idle_tunnels_are_evicted_after_inactivity_and_reopened_on_demand() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let cloud = fake(root.clone());
    let servers = ServerConnections::new(cloud.clone());
    runtime().block_on(async {
        // Open a tunnel on demand, then drop our borrowed handle.
        let access = servers.access(FOLDER).await.unwrap();
        assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
        // While a caller still holds `access` (strong_count > 1), eviction keeps it open!
        assert_eq!(servers.evict_idle_tunnels(Duration::ZERO).await, 0);
        drop(access);
        // Once idle with no active borrows, eviction closes and releases the slot.
        assert_eq!(servers.evict_idle_tunnels(Duration::ZERO).await, 1);
        // Subsequent access reopens cleanly on demand.
        let _reopened = servers.access(FOLDER).await.unwrap();
        assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
    });
}

#[test]
fn relay_epochs_belong_to_one_machine_and_unknown_transports_fail_closed() {
    let machine = uuid::Uuid::new_v4();
    let other = uuid::Uuid::new_v4();
    let boot = uuid::Uuid::new_v4();
    let snapshot = |kind: &str| {
        serde_json::json!({"devices":[
            {"id":machine,"name":"CNM","online":true,"state":"active",
             "routes":[{"kind":kind,"instance_id":boot,"epoch":uuid::Uuid::new_v4()}]},
            {"id":other,"name":"CNM","online":false,"state":"active","routes":[]}
        ]})
    };
    let a = parse_catalog(&snapshot("relay")).unwrap();
    let b = parse_catalog(&snapshot("relay")).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].id, b[0].id);
    assert!(a[0].online);
    assert!(!a[1].online);
    assert_ne!(a[0].routes, b[0].routes);
    assert!(!parse_catalog(&snapshot("unknown")).unwrap()[0].online);
}

#[test]
fn only_one_explicit_home_is_preferred_and_never_replaces_a_remembered_path() {
    use super::super::testing::DEVICE;
    let home = "81470e89-f28e-46de-a978-60e7b9938c64";
    let mut data = json!({"devices":[{
        "id":DEVICE, "name":"CNM", "state":"active", "online":true, "folders":[
            {"id":FOLDER,"name":"Home","state":"active","capabilities":["folder.read"]},
            {"id":home,"name":"Home","state":"active","is_home":true,
             "capabilities":["folder.read","folder.write","folder.agent"]}
        ]
    }]});
    let device = parse_catalog(&data).unwrap().pop().unwrap();
    assert_eq!(device.entry_project(None).unwrap().id, home);
    assert_eq!(device.entry_project(Some(FOLDER)).unwrap().id, FOLDER);
    assert!(device.entry_project(Some("withdrawn")).is_none());
    data["devices"][0]["managed_by"] = json!("cloud");
    assert!(
        parse_catalog(&data).unwrap()[0]
            .entry_project(None)
            .is_none()
    );
    data["devices"][0]["managed_by"] = Value::Null;
    data["devices"][0]["folders"][0]["is_home"] = json!(true);
    assert!(
        parse_catalog(&data).unwrap()[0]
            .entry_project(None)
            .is_none()
    );
}

#[test]
fn only_confirmed_offline_reports_the_other_computer_as_offline() {
    use super::super::files::Availability as State;
    for (source, expected) in [
        (AuthError::Http(422), State::Protocol),
        (AuthError::Http(403), State::Registration),
        (AuthError::Expired, State::Session),
        (AuthError::SecureStorage, State::Identity),
        (AuthError::Unavailable, State::Network),
    ] {
        let error = caller_failure(source);
        assert_eq!(State::of(&error), expected);
        // Reconnection events previously collapsed every failure to offline.
        assert_eq!(State::of(&ServerError::new(&error.code)), expected);
    }
    for (code, expected) in [
        ("device_disconnected", State::Network),
        ("device_timeout", State::Network),
        ("device_busy", State::Busy),
        ("device_offline", State::Offline),
        ("folder_unavailable", State::Revoked),
    ] {
        assert_eq!(State::of(&ServerError::new(code)), expected);
    }
}

#[test]
fn cached_channels_are_fenced_by_grant_and_registration_changes_on_the_same_route() {
    let temp = tempfile::tempdir().unwrap();
    let cloud = fake(temp.path().to_owned());
    let servers = ServerConnections::new(cloud);
    runtime().block_on(async {
        for scenario in 0..3 {
            let before = servers.access(FOLDER).await.unwrap();
            let mut devices = servers.catalog().await.unwrap();
            assert!(Arc::ptr_eq(&before, &servers.access(FOLDER).await.unwrap()));
            match scenario {
                0 => devices[0].folders[0]
                    .capabilities
                    .retain(|c| *c != Capability::Shell),
                1 => devices[0].registration_id = uuid::Uuid::new_v4().to_string(),
                _ => devices[0].folders[0].revision += 1,
            }
            servers.observe_catalog(&devices);
            let slot = servers.slots.lock().unwrap()[FOLDER].clone();
            assert!(slot.open.lock().await.is_none());
        }
    });
}

#[test]
fn a_folder_closed_during_ssh_setup_never_returns_its_late_handle() {
    let temp = tempfile::tempdir().unwrap();
    let cloud = fake(temp.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    // Pause the in-memory tunnel after the catalog and certificate, before ready.
    let gate = cloud.refuse.lock().unwrap();
    let pending = runtime().spawn({
        let servers = servers.clone();
        async move { servers.access(FOLDER).await }
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while cloud.tunnels.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "test tunnel never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    servers.close(FOLDER);
    drop(gate);
    let late = runtime().block_on(pending).unwrap();
    assert!(late.is_err(), "closed folder returned a late SSH handle");
    // Closing a folder is distinct from ending a login. A fresh open can succeed.
    runtime().block_on(servers.access(FOLDER)).unwrap();
}

#[test]
fn retiring_a_login_stops_file_watches_without_reconnecting_or_publishing_a_late_row() {
    let temp = tempfile::tempdir().unwrap();
    let cloud = fake(crate::platform::paths::canonical_user_path(temp.path()).unwrap());
    let servers = ServerConnections::new(cloud.clone());
    let (events, received) = std::sync::mpsc::channel();
    let watcher = servers.clone();
    let watch = runtime().spawn(async move {
        watcher
            .watch(FOLDER, move |event| events.send(event).is_ok())
            .await
    });
    let first = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(first, FolderEvent::Change { .. }), "{first:?}");
    servers.retire();
    runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(2), watch)
            .await
            .unwrap()
            .unwrap();
        servers
            .watch(FOLDER, |_| panic!("a retired login cannot start a watch"))
            .await;
        let list = Request::List {
            path: String::new(),
        };
        assert_eq!(
            servers.request(FOLDER, &list).await.unwrap_err().code,
            "cancelled"
        );
    });
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}
