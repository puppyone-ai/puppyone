use super::*;
use crate::features::hosts::link::SharedFolder;
use crate::workspace::hosts::{access::FolderAccess, identity::Owner, registry::Execution};

#[test]
fn reporting_requires_a_live_matching_grant_and_a_working_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let scope = SharedAgentScope::new();
    let mut status = HostStatus {
        active: Some(Owner {
            account_id: "a".into(),
            device_id: "one".into(),
        }),
        supported: Some(FolderAccess::personal(true, true)),
        folders: vec![SharedFolder {
            folder_id: "shared".into(),
            root_path: root.to_owned(),
            writable: true,
            execution: Execution {
                agent: true,
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(scope.allowed_roots().is_empty());
    scope.sync_from_status(Some(&status));
    assert_eq!(
        scope.resolve_shared_folder(root),
        Some(("one".into(), "shared".into()))
    );
    for denied in [
        HostStatus {
            paused: true,
            ..status.clone()
        },
        HostStatus {
            device_id: Some("two".into()),
            ..status.clone()
        },
        HostStatus {
            supported: Some(FolderAccess::personal(true, false)),
            ..status.clone()
        },
        HostStatus {
            folders: vec![],
            ..status.clone()
        },
    ] {
        scope.sync_from_status(Some(&denied));
        assert!(scope.allowed_roots().is_empty());
    }
    status.folders[0].writable = false;
    scope.sync_from_status(Some(&status));
    assert!(scope.allowed_roots().is_empty());
    status.folders[0].writable = true;
    scope.sync_from_status(Some(&status));
    assert_eq!(scope.allowed_roots().len(), 1);
    scope.sync_from_status(None);
    assert!(scope.allowed_roots().is_empty());
    assert!(scope.device_id().is_none());
}
