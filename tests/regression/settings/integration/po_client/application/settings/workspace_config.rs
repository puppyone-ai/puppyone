use super::*;
use core::prelude::v1::test;

#[test]
fn legacy_documents_normalize_like_the_product() {
    let config = WorkspaceConfig::normalize(&json!({
        "version": 2,
        "git": {"primaryRemote": "origin", "watchedBranch": "main", "kept": 1},
        "backup": {"enabled": true},
        "custom": {"dropped": 1}
    }))
    .unwrap();
    assert_eq!(config.source_service, Service::Github);
    assert_eq!(config.source_remote.as_deref(), Some("origin"));
    assert_eq!(config.source_branch.as_deref(), Some("main"));
    assert!(config.backup_enabled);
    assert_eq!(config.backup_remote.as_deref(), Some("origin"));
    let out = config.to_json();
    assert_eq!(out["version"], 3);
    // A section keeps the fields it does not name; nothing else is kept.
    assert_eq!(out["git"]["kept"], 1);
    assert!(out.get("custom").is_none());
    assert_eq!(out["sync"]["sourceOfTruth"]["branch"], "main");
    assert!(WorkspaceConfig::normalize(&json!({"version": 9})).is_err());
    // `localWorkspaceArchitecture`: version 1 Git metadata becomes the
    // version 3 source of truth.
    let out = WorkspaceConfig::normalize(&json!({
        "version": 1,
        "git": {"primaryRemote": "origin", "watchedBranch": "main"},
        "backup": {"enabled": true, "service": "github"}
    }))
    .unwrap()
    .to_json();
    assert_eq!(out["version"], 3);
    assert_eq!(
        out["sync"]["sourceOfTruth"],
        json!({"service": "github", "remote": "origin", "branch": "main"})
    );
    assert_eq!(
        out["backup"],
        json!({"enabled": true, "service": "github", "remote": "origin", "branch": "main"})
    );
    // Historical Cloud, Project and checkout identity is stripped, and
    // an obsolete local Project id is ignored.
    for legacy in [
        json!({"version": 2,
                "project": {"id": "01234567-89ab-4def-8123-456789abcdef",
                            "workspaceInstanceId": "workspace-instance-1234"},
                "cloud": {"projectId": "cloud-project-123", "origin": "https://API.PUPPYONE.AI"}}),
        json!({"project": {"id": "not-a-uuid"}}),
    ] {
        let out = WorkspaceConfig::normalize(&legacy).unwrap().to_json();
        assert_eq!(out["version"], 3);
        assert!(out.get("project").is_none() && out.get("cloud").is_none());
    }
    let unsupported = WorkspaceConfig::normalize(&json!({"version": 4})).unwrap_err();
    assert!(unsupported.contains("Unsupported PuppyOne config version"));
}

#[test]
fn writes_are_atomic_private_and_round_trip() {
    let root = std::env::temp_dir().join(format!("po-config-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    assert_eq!(read(&root).unwrap(), WorkspaceConfig::default());
    let mut config = WorkspaceConfig::default();
    config.set_source(Service::Github, Some("origin".into()), Some("dev".into()));
    let saved = write(&root, &config).unwrap();
    assert!(
        saved
            .updated_at
            .as_deref()
            .is_some_and(|at| at.ends_with('Z') && at.len() == 24)
    );
    let back = read(&root).unwrap();
    assert!(back.same(&saved));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(root.join(DIR).join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let saved_meta = fs::symlink_metadata(root.join(DIR).join(FILE)).unwrap();
    assert!(
        saved_meta.file_type().is_file(),
        "a regular file in the workspace"
    );
    let _ = fs::remove_dir_all(root);
}

/// `workspace config containment`: a `.puppyone` that is a link is
/// neither read nor written through.
#[cfg(unix)]
#[test]
fn a_linked_config_directory_is_refused_for_reads_and_writes() {
    let root = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let target = external.path().join("config-target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join(FILE), r#"{"project":{"name":"secret"}}"#).unwrap();
    std::os::unix::fs::symlink(&target, root.path().join(DIR)).unwrap();
    assert!(read(root.path()).unwrap_err().contains("real directory"));
    assert!(
        write(root.path(), &WorkspaceConfig::default())
            .unwrap_err()
            .contains("real directory")
    );
    assert_eq!(
        fs::read_to_string(target.join(FILE)).unwrap(),
        r#"{"project":{"name":"secret"}}"#
    );
}
