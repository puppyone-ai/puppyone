use super::*;
use crate::features::computers::server_connection::SharedFolder;
use po_client::server_access::{
    access::{Execution, FolderAccess},
    identity::Owner,
};

#[test]
fn reporting_requires_a_live_matching_grant_and_a_working_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let scope = SharedAgentScope::new();
    let mut status = LocalServerStatus {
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
        LocalServerStatus {
            paused: true,
            ..status.clone()
        },
        LocalServerStatus {
            device_id: Some("two".into()),
            ..status.clone()
        },
        LocalServerStatus {
            supported: Some(FolderAccess::personal(true, false)),
            ..status.clone()
        },
        LocalServerStatus {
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

fn personal_server(root: PathBuf) -> LocalServerStatus {
    LocalServerStatus {
        device_id: Some("cnm".into()),
        deployment: Some("https://api.example.com".into()),
        personal_owner: true,
        active: Some(Owner {
            account_id: "me".into(),
            device_id: "cnm".into(),
        }),
        supported: Some(FolderAccess::personal(true, true)),
        folders: vec![SharedFolder {
            folder_id: "work".into(),
            root_path: root,
            writable: true,
            execution: Execution {
                agent: true,
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn files_screen_files_does_not_republish_the_agent_inventory() {
    let root = tempfile::tempdir().unwrap();
    let mut host = personal_server(root.path().to_path_buf());
    let scope = SharedAgentScope::new();
    let mut changes = scope.subscribe();
    scope.sync_from_status(Some(&host));
    changes.try_recv().unwrap();
    for viewing in [true, false] {
        host.screen_viewing = viewing;
        host.screen_mode = Some("view".into());
        scope.sync_from_status(Some(&host));
        assert!(
            changes.try_recv().is_err(),
            "Screen changed the session inventory"
        );
    }
    host.folders.clear();
    scope.sync_from_status(Some(&host));
    changes
        .try_recv()
        .expect("removing an Agent grant must reconcile");
    assert!(scope.resolve_shared_folder(root.path()).is_none());
}

#[test]
fn personal_home_status_requires_a_matching_host_and_active_agent_grant() {
    let home = crate::platform::paths::home_dir();
    let mut host = personal_server(home.clone());
    let scope = SharedAgentScope::new();
    scope.sync_from_status(Some(&host));
    assert!(scope.resolve_shared_folder(&home).is_none());
    host.folders[0].personal_home = true;
    scope.sync_from_status(Some(&host));
    assert!(scope.matches_publisher("cnm", "https://api.example.com", "me"));
    assert!(!scope.matches_publisher("cnm", "https://api.example.com", "other"));
    assert!(!scope.matches_publisher("cnm", "https://other.example.com", "me"));
    assert_eq!(
        scope.resolve_shared_folder(&home),
        Some(("cnm".into(), "work".into()))
    );
    host.personal_owner = false;
    scope.sync_from_status(Some(&host));
    assert!(scope.resolve_shared_folder(&home).is_none());
    host.personal_owner = true;
    host.folders[0].execution.agent = false;
    scope.sync_from_status(Some(&host));
    assert!(scope.resolve_shared_folder(&home).is_none());
}
