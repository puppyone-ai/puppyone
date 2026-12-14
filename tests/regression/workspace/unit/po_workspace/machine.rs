use super::*;
use core::prelude::v1::test;

#[test]
fn machine_id_roundtrips_and_stays_compatible_with_legacy_local() {
    let local: MachineId = serde_json::from_str("\"local\"").unwrap();
    assert_eq!(local, MachineId::Local);
    assert_eq!(serde_json::to_string(&local).unwrap(), "\"local\"");

    let cloud = MachineId::cloud("org-team-1");
    let cloud_json = serde_json::to_string(&cloud).unwrap();
    assert_eq!(cloud_json, "\"cloud:org-team-1\"");
    assert_eq!(
        serde_json::from_str::<MachineId>(&cloud_json).unwrap(),
        cloud
    );
    assert_eq!(cloud.cloud_id(), Some("org-team-1"));

    let remote = MachineId::remote("host-studio");
    let remote_json = serde_json::to_string(&remote).unwrap();
    assert_eq!(remote_json, "\"remote:host-studio\"");
    assert_eq!(
        serde_json::from_str::<MachineId>(&remote_json).unwrap(),
        remote
    );

    assert!(serde_json::from_str::<MachineId>("\"cloud:\"").is_err());
    assert!(serde_json::from_str::<MachineId>("\"unknown\"").is_err());

    let cloud_root = MachineId::cloud_tab_root("proj-alpha");
    assert_eq!(
        MachineId::cloud_project_from_tab_root(&cloud_root),
        Some("proj-alpha")
    );
    assert_eq!(
        MachineId::from_tab_root(&cloud_root),
        MachineId::cloud("proj-alpha")
    );
    assert_eq!(
        MachineId::cloud_project_from_tab_root(Path::new("/Users/me/repo")),
        None
    );
    assert_eq!(
        MachineId::from_tab_root(Path::new("/Users/me/repo")),
        MachineId::Local
    );

    let remote_root = MachineId::remote_tab_root("dev-a", "folder-1");
    assert_eq!(
        MachineId::remote_target_from_tab_root(&remote_root),
        Some(("dev-a", "folder-1"))
    );
    assert_eq!(
        MachineId::from_tab_root(&remote_root),
        MachineId::remote("dev-a")
    );
}

#[test]
fn machine_and_session_classification_covers_all_four_ownership_kinds() {
    let machines = vec![
        CloudMachine {
            id: "org-personal".into(),
            name: "Personal".into(),
            is_default: true,
            ..Default::default()
        },
        CloudMachine {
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
        MachineId::Local.classify(&entries, &machines),
        MachineKind::ThisComputer
    );
    assert_eq!(
        MachineId::remote("dev-mac-mini").classify(&entries, &machines),
        MachineKind::OtherComputer
    );
    // Organization-keyed Cloud Machine IDs resolve directly.
    assert_eq!(
        MachineId::cloud("org-personal").classify(&entries, &machines),
        MachineKind::PersonalCloud
    );
    assert_eq!(
        MachineId::cloud("org-team").classify(&entries, &machines),
        MachineKind::TeamCloud
    );
    // Project-keyed Cloud Machine IDs resolve via CloudEntry.org.
    assert_eq!(
        MachineId::cloud("proj-personal").classify(&entries, &machines),
        MachineKind::PersonalCloud
    );
    assert_eq!(
        MachineId::cloud("proj-team").classify(&entries, &machines),
        MachineKind::TeamCloud
    );
    // Unknown Cloud IDs return None for classify_known and TeamCloud for classify.
    assert_eq!(
        MachineId::cloud("proj-unknown").classify_known(&entries, &machines),
        None
    );
    assert_eq!(
        MachineId::cloud("proj-unknown").classify(&entries, &machines),
        MachineKind::TeamCloud
    );

    // Session target helpers resolve to the same four kinds.
    assert_eq!(
        MachineId::classify_session(None, None, &entries, &machines),
        MachineKind::ThisComputer
    );
    assert_eq!(
        MachineId::classify_session(Some("proj-personal"), None, &entries, &machines),
        MachineKind::PersonalCloud
    );
    assert_eq!(
        MachineId::classify_session(Some("proj-team"), None, &entries, &machines),
        MachineKind::TeamCloud
    );
    assert_eq!(
        MachineId::classify_session(None, Some("dev-mac-mini"), &entries, &machines),
        MachineKind::OtherComputer
    );
    assert_eq!(
        MachineId::from_session_target(Some(""), Some("")),
        MachineId::Local
    );
}
