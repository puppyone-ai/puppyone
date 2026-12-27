use super::*;
use crate::application::computers::LocalMachine;
use crate::cloud_access::devices::status::RemoteSessionState;
use serde_json::json;

fn login() -> Login {
    let (broker, _) = crate::cloud_access::account::responding_account_fixture(Arc::new(|_| {
        panic!("detached session feeds never issue requests")
    }));
    let binding = broker.signed_in_binding().unwrap();
    (broker, binding)
}

fn event(id: &str) -> Frame {
    Frame::Event(ServerStatusStreamEvent::Status {
        device_id: id.into(),
        folder_id: "f".into(),
        session_id: "s".into(),
        generation: 1,
        revision: 1,
        state: RemoteSessionState::NeedsApproval,
        occurred_at: String::new(),
    })
}

#[test]
fn logout_and_login_ignore_old_requests_events_and_refusals() {
    let mut feed = SessionFeed::default();
    let owner = login();
    let mut next = owner.clone();
    next.1.instance = uuid::Uuid::new_v4();
    let registry = MachineRegistry::default();
    assert!(feed.ensure(Some(owner), &registry));
    let epoch = feed.epoch;
    let cancelled = feed.connection.as_ref().unwrap().cancel.clone();
    feed.store_mut().toggle_device_muted("a");
    assert!(feed.ensure(Some(next.clone()), &registry));
    assert!(cancelled.is_cancelled());
    assert!(!feed.store().is_device_muted("a"));
    feed.reconciling = true;
    for frame in [
        event("a"),
        Frame::Foreground {
            revision: 0,
            devices: Some(vec![]),
        },
        Frame::Retired,
    ] {
        assert!(
            feed.apply(FeedMessage { epoch, frame }, &registry)
                .is_none()
        );
        assert_eq!(feed.authority(), Some(&next.1));
        assert!(feed.reconciling);
    }
    assert!(feed.store().devices().is_empty());
    assert!(feed.sync_directory(None, &registry));
    assert!(feed.authority().is_none());
    assert!(!feed.reconciling);
}

#[test]
fn foreground_snapshots_cannot_erase_a_newer_stream_frame() {
    let mut feed = SessionFeed::default();
    let registry = MachineRegistry::default();
    feed.ensure(Some(login()), &registry);
    let epoch = feed.epoch;
    let revision = feed.revision;
    feed.reconciling = true;
    let effect = feed.apply(
        FeedMessage {
            epoch,
            frame: event("A"),
        },
        &registry,
    );
    assert!(
        matches!(effect,Some(FeedEffect::Update{notifications,directory:None}) if notifications.len()==1)
    );
    let frame = Frame::Foreground {
        revision,
        devices: Some(vec![]),
    };
    assert!(
        feed.apply(FeedMessage { epoch, frame }, &registry)
            .is_none()
    );
    assert!(!feed.reconciling);
    assert!(feed.store().session("a", "s").is_some());
    let frame = Frame::Snapshot(vec![]);
    assert!(matches!(
        feed.apply(FeedMessage { epoch, frame }, &registry),
        Some(FeedEffect::Update {
            directory: Some(DirectoryRefresh::IfStale),
            ..
        })
    ));
    assert!(feed.store().devices().is_empty());
}

#[test]
fn catalog_binds_early_frames_and_hides_managed_and_local_identities() {
    let mut feed = SessionFeed::default();
    let mut registry = MachineRegistry::default();
    let owner = login();
    feed.ensure(Some(owner.clone()), &registry);
    let epoch = feed.epoch;
    for id in ["WIN", "VM", "MAC"] {
        assert!(
            feed.apply(
                FeedMessage {
                    epoch,
                    frame: event(id)
                },
                &registry
            )
            .is_some()
        );
    }
    let stable = uuid::Uuid::new_v4().to_string();
    registry.replace_devices(
        serde_json::from_value(json!([
            {"id":stable, "registration_id":"win", "name":"pc","state":"active"},
            {"id":"vm","managed_by":"project","name":"vm","state":"active"}
        ]))
        .unwrap(),
    );
    registry.observe_local(LocalMachine {
        device_id: Some(uuid::Uuid::new_v4()),
        current: Some("mac".into()),
        resolving: true,
        ..Default::default()
    });
    assert!(feed.sync_directory(Some(&owner.1), &registry));
    assert_eq!(feed.store().devices().len(), 1);
    assert_eq!(
        feed.store().session(&stable, "s").unwrap().device_id,
        stable
    );
    for id in ["MAC", "VM", "Unidentified"] {
        assert!(
            feed.apply(
                FeedMessage {
                    epoch,
                    frame: event(id)
                },
                &registry
            )
            .is_none()
        );
    }
    let frame = Frame::Event(ServerStatusStreamEvent::Device {
        device_id: "WIN".into(),
        online: true,
        window_online: Some(true),
        occurred_at: String::new(),
    });
    assert!(matches!(
        feed.apply(FeedMessage { epoch, frame }, &registry),
        Some(FeedEffect::Update {
            directory: Some(DirectoryRefresh::Force),
            ..
        })
    ));
    assert_eq!(feed.store().devices().len(), 1);
    assert!(feed.store().device(&stable).unwrap().online);
}

#[test]
fn pending_local_identity_retries_when_only_the_directory_changes() {
    let mut feed = SessionFeed::default();
    let mut registry = MachineRegistry::default();
    let account = login();
    let align = |feed: &mut SessionFeed, registry: &MachineRegistry| {
        feed.align(Some(account.clone()), Some(&account.1), registry)
    };
    registry.observe_local(LocalMachine {
        device_id: Some(uuid::Uuid::new_v4()),
        resolving: true,
        ..Default::default()
    });
    assert!(!align(&mut feed, &registry));
    assert!(feed.authority().is_none());
    registry.replace_devices(
        serde_json::from_value(json!([
            {"id":uuid::Uuid::new_v4(),"registration_id":"win","name":"WIN","state":"active"}
        ]))
        .unwrap(),
    );
    assert!(align(&mut feed, &registry));
    assert_eq!(feed.authority(), Some(&account.1));
    assert!(!align(&mut feed, &registry));
    let mut stale = account.1.clone();
    stale.instance = uuid::Uuid::new_v4();
    assert!(feed.align(Some(account), Some(&stale), &registry));
    assert!(feed.authority().is_none());
}
