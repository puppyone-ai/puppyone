use super::*;
use core::prelude::v1::test;

#[test]
fn device_id_roundtrips_and_stays_compatible_with_legacy_local() {
    let local: ConnectionTarget = serde_json::from_str("\"local\"").unwrap();
    assert_eq!(local, ConnectionTarget::Local);
    assert_eq!(serde_json::to_string(&local).unwrap(), "\"local\"");

    let cloud = ConnectionTarget::cloud("org-team-1");
    let cloud_json = serde_json::to_string(&cloud).unwrap();
    assert_eq!(cloud_json, "\"cloud:org-team-1\"");
    assert_eq!(
        serde_json::from_str::<ConnectionTarget>(&cloud_json).unwrap(),
        cloud
    );
    assert_eq!(cloud.cloud_id(), Some("org-team-1"));

    let remote = ConnectionTarget::remote("host-studio");
    let remote_json = serde_json::to_string(&remote).unwrap();
    assert_eq!(remote_json, "\"remote:host-studio\"");
    assert_eq!(
        serde_json::from_str::<ConnectionTarget>(&remote_json).unwrap(),
        remote
    );

    assert!(serde_json::from_str::<ConnectionTarget>("\"cloud:\"").is_err());
    assert!(serde_json::from_str::<ConnectionTarget>("\"unknown\"").is_err());

    let cloud_root = ConnectionTarget::cloud_tab_root("proj-alpha");
    assert_eq!(
        ConnectionTarget::cloud_project_from_tab_root(&cloud_root),
        Some("proj-alpha")
    );
    assert_eq!(
        ConnectionTarget::from_tab_root(&cloud_root),
        ConnectionTarget::cloud("proj-alpha")
    );
    assert_eq!(
        ConnectionTarget::cloud_project_from_tab_root(Path::new("/Users/me/repo")),
        None
    );
    assert_eq!(
        ConnectionTarget::from_tab_root(Path::new("/Users/me/repo")),
        ConnectionTarget::Local
    );

    let remote_root = ConnectionTarget::remote_tab_root("dev-a", "folder-1");
    assert_eq!(
        ConnectionTarget::remote_target_from_tab_root(&remote_root),
        Some(("dev-a", "folder-1"))
    );
    assert_eq!(
        ConnectionTarget::from_tab_root(&remote_root),
        ConnectionTarget::remote("dev-a")
    );
}

#[test]
fn machine_and_session_classification_separates_computers_from_membership() {
    let machines = vec![
        OrganizationMembership {
            id: "org-personal".into(),
            name: "Personal".into(),
            is_default: true,
            ..Default::default()
        },
        OrganizationMembership {
            id: "org-team".into(),
            name: "Acme Team".into(),
            is_default: false,
            ..Default::default()
        },
    ];
    let entries = vec![
        CloudEntry {
            id: "proj-personal".into(),
            name: "My Cloud Mac".into(),
            org: Some("org-personal".into()),
            ..Default::default()
        },
        CloudEntry {
            id: "proj-team".into(),
            name: "Team Studio".into(),
            org: Some("org-team".into()),
            ..Default::default()
        },
    ];

    assert_eq!(
        ConnectionTarget::Local.classify(&entries, &machines),
        MachineKind::ThisComputer
    );
    assert_eq!(
        ConnectionTarget::remote("dev-mac-mini").classify(&entries, &machines),
        MachineKind::OtherComputer
    );
    // A membership can never be navigated as a computer, even when its
    // identifier also occurs in the computer ID namespace.
    assert_eq!(
        ConnectionTarget::cloud("org-personal").classify_known(&entries, &machines),
        None
    );
    let collision = CloudEntry {
        id: "org-personal".into(),
        org: Some("org-team".into()),
        ..Default::default()
    };
    assert_eq!(
        ConnectionTarget::cloud("org-personal").classify_known(&[collision], &machines),
        Some(MachineKind::Cloud)
    );
    assert_eq!(
        ConnectionTarget::cloud("proj-personal").classify(&entries, &machines),
        MachineKind::Cloud
    );
    assert_eq!(
        ConnectionTarget::cloud("proj-team").classify(&entries, &machines),
        MachineKind::Cloud
    );
    // Unknown Cloud IDs return None for classify_known and Cloud for classify.
    assert_eq!(
        ConnectionTarget::cloud("proj-unknown").classify_known(&entries, &machines),
        None
    );
    assert_eq!(
        ConnectionTarget::cloud("proj-unknown").classify(&entries, &machines),
        MachineKind::Cloud
    );

    // Session target helpers resolve to the same three kinds.
    assert_eq!(
        ConnectionTarget::classify_session(None, None, &entries, &machines),
        MachineKind::ThisComputer
    );
    assert_eq!(
        ConnectionTarget::classify_session(Some("proj-personal"), None, &entries, &machines),
        MachineKind::Cloud
    );
    assert_eq!(
        ConnectionTarget::classify_session(Some("proj-team"), None, &entries, &machines),
        MachineKind::Cloud
    );
    assert_eq!(
        ConnectionTarget::classify_session(None, Some("dev-mac-mini"), &entries, &machines),
        MachineKind::OtherComputer
    );
    assert_eq!(
        ConnectionTarget::from_session_target(Some(""), Some("")),
        ConnectionTarget::Local
    );
}

#[test]
fn discovery_is_local_first_and_scoped_to_the_current_owner() {
    use crate::workspace::hosts::{protocol::Capability, remote::parse_catalog};
    let mut registry = MachineRegistry::default();
    let here = uuid::Uuid::new_v4();
    let current = uuid::Uuid::new_v4().to_string();
    let old = uuid::Uuid::new_v4().to_string();
    let peer = uuid::Uuid::new_v4().to_string();
    let managed = uuid::Uuid::new_v4().to_string();
    let path = uuid::Uuid::new_v4().to_string();
    let row = |id: &str| {
        serde_json::json!({
            "id": id, "name": "Steve", "online": true, "state": "active",
            "folders":[{"id":path, "name":"src", "state":"active", "capabilities":["folder.read"]}]
        })
    };
    let project = CloudEntry {
        id: "vm-one".into(),
        ..Default::default()
    };
    let projects = [project.clone(), project];
    registry.observe_local(LocalMachine {
        device_id: Some(here),
        resolving: true,
        ..Default::default()
    });
    registry.replace_devices(
        parse_catalog(&serde_json::json!({"devices":[
            row(&current), row(&old), row(&peer), row(&managed), row(&peer.to_uppercase())
        ]}))
        .unwrap(),
    );
    assert_eq!(registry.routes(&[]).count(), 1);
    registry.observe_local(LocalMachine {
        device_id: Some(here),
        current: Some(current.clone()),
        previous: Some(old.clone()),
        resolving: false,
    });
    assert!(registry.relay(&managed).is_some());
    registry.set_managed([managed.clone()].into());
    assert_eq!(
        registry
            .routes(&projects)
            .map(MachineRoute::target)
            .collect::<Vec<_>>(),
        [
            ConnectionTarget::Local,
            ConnectionTarget::cloud("vm-one"),
            ConnectionTarget::remote(&peer)
        ]
    );
    assert_eq!(
        registry
            .device_route(&current.to_uppercase())
            .unwrap()
            .target(),
        ConnectionTarget::Local
    );
    assert!(!registry.excludes_status(&peer));
    for id in [&old, &current, &managed] {
        assert!(registry.excludes_status(id));
        assert!(
            registry
                .resolve_path(id, Some(&path), Capability::Read)
                .is_none()
        );
    }
    assert!(
        registry
            .resolve_path(&peer, Some(&path), Capability::Read)
            .is_some()
    );
    assert!(
        registry
            .resolve_path(&peer, Some(&path), Capability::Agent)
            .is_none()
    );
    assert!(
        registry
            .resolve_path(&peer, Some("gone"), Capability::Read)
            .is_none()
    );
    registry.clear_account();
    assert!(registry.device_route(&current).is_none());
    assert!(registry.relay(&peer).is_none());
    assert_eq!(registry.routes(&[]).count(), 1);
    assert_eq!(registry.local().device_id, Some(here));
    assert!(!registry.local().contains(&old));
}

#[test]
fn one_device_id_follows_a_profile_across_clients_and_new_registrations() {
    use crate::workspace::hosts::remote::parse_catalog;
    use uuid::Uuid;
    let stable = Uuid::new_v4();
    let id = DeviceId::personal(stable);
    let old = Uuid::new_v4().to_string();
    let next = Uuid::new_v4().to_string();
    let snapshot = |registration: &str| {
        parse_catalog(&serde_json::json!({"devices":[
        {"id":registration, "registration_id":registration, "device_id":stable, "name":"STEVE", "state":"active"},
        {"id":Uuid::new_v4(), "device_id":"vm:project", "name":"STEVE"},
        {"id":Uuid::new_v4(), "device_id":"broken", "name":"STEVE"},
        {"id":Uuid::new_v4(), "registration_id":registration, "name":"STEVE"}
    ]})).unwrap()
    };

    let mut mac = MachineRegistry::default();
    mac.observe_local(LocalMachine {
        device_id: Some(stable),
        ..Default::default()
    });
    let local = mac.connection_for(&id, &[]).unwrap();
    assert_eq!(local.target(), ConnectionTarget::Local);
    assert_eq!(local.device_id(), Some(id.clone()));
    mac.replace_devices(snapshot(&old));
    assert_eq!(
        mac.peers().count(),
        0,
        "no relay back to self even before IPC knows the registration"
    );
    assert!(mac.relay(&old).is_none());
    mac.observe_local(LocalMachine {
        device_id: Some(stable),
        current: Some(old.clone()),
        ..Default::default()
    });
    assert_eq!(mac.this_registration().unwrap().id, id.as_str());
    mac.clear_account();
    assert_eq!(
        mac.device_route(id.as_str()).unwrap().target(),
        ConnectionTarget::Local
    );

    let mut pc = MachineRegistry::default();
    pc.replace_devices(snapshot(&old));
    let projects = [CloudEntry {
        id: "project".into(),
        ..Default::default()
    }];
    let vm = pc
        .connection_for(&DeviceId::cloud("project"), &projects)
        .unwrap();
    assert_eq!(vm.target(), ConnectionTarget::cloud("project"));
    assert_eq!(pc.peers().count(), 1);
    let relay = pc.connection_for(&id, &projects).unwrap();
    assert_eq!(relay.target(), ConnectionTarget::remote(id.as_str()));
    assert_eq!(relay.device_id(), Some(id.clone()));
    assert_eq!(pc.relay(&old).unwrap().id, id.as_str());
    pc.replace_devices(snapshot(&next));
    assert!(pc.relay(&old).is_none());
    assert_eq!(pc.relay(id.as_str()).unwrap().registration(), next);
    pc.set_managed([next].into());
    assert!(pc.connection_for(&id, &projects).is_none());
}
