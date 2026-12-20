use super::*;
use crate::workspace::cloud::livery::LiverySpec;
use serde_json::json;

#[test]
fn disk_cache_hydrates_on_ensure_persists_livery_and_clears_on_sign_out() {
    let dir = tempfile::tempdir().expect("tempdir");
    let scope = "scope-disk";
    let initial = vec![OrganizationMembership {
        id: "org-1".into(),
        name: "Personal".into(),
        is_default: true,
        role: Some("owner".into()),
        can_manage_space: true,
        can_create_projects: true,
        plan_id: Some("free".into()),
        livery_family: Some(LiveryFamily::Stars),
        livery_seed: Some(2048),
    }];
    cache::write(dir.path(), scope, &initial);

    struct NoopTransport;
    impl services::Transport for NoopTransport {
        fn request(
            &self,
            _request: crate::cloud::auth::model::ApiRequest,
        ) -> services::Result<serde_json::Value> {
            Ok(json!({"organizations": []}))
        }
    }
    let client = services::Client::new(Arc::new(NoopTransport));

    // Cold start hydrates from disk before the network job returns.
    let mut store = CloudMachinesCore::new(Some(dir.path().to_path_buf()));
    let step = store.ensure(
        true,
        false,
        false,
        false,
        Some(("auth-1".into(), scope.into(), client)),
    );
    assert!(step.notify && step.job.is_none());
    assert_eq!(store.status(), Status::Ready);
    assert_eq!(store.machines().len(), 1);
    assert_eq!(
        store.machines()[0].livery(),
        LiverySpec {
            family: LiveryFamily::Stars,
            seed: 2048,
        }
    );

    // Optimistic livery update persists immediately to disk.
    assert!(store.set_machine_livery("org-1", LiveryFamily::Tartan, 14_321));
    let persisted = cache::read(dir.path(), scope).expect("cached");
    assert_eq!(persisted[0].livery_family, Some(LiveryFamily::Tartan));
    assert_eq!(persisted[0].livery_seed, Some(4321));

    // Explicit sign-out removes the disk cache file.
    let out = store.ensure(true, false, false, true, None);
    assert!(out.notify);
    assert!(cache::read(dir.path(), scope).is_none());
}

/// `settingsSpace.test.ts`: cached legacy kinds read as spaces and
/// stay with their account.
#[test]
fn cached_legacy_spaces_read_as_spaces_for_their_account_only() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(cache::FILE),
        serde_json::to_vec(&json!({"scope": "account-a", "spaces": [
            {"id": "a", "name": "A", "kind": "personal", "isDefault": true,
                "canCreateProjects": true, "canManageSpace": true},
            {"id": "b", "name": "B", "kind": "team", "canCreateProjects": true,
                "canManageSpace": false},
            {"id": "c", "name": "C", "kind": "other", "canCreateProjects": true},
        ]}))
        .unwrap(),
    )
    .unwrap();
    let restored = cache::read(dir.path(), "account-a").unwrap();
    assert_eq!(
        restored.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        restored
            .iter()
            .map(|s| s.can_manage_space)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert!(cache::read(dir.path(), "account-b").is_none());
    cache::write(dir.path(), "account-a", &restored);
    assert_eq!(cache::read(dir.path(), "account-a").unwrap(), restored);
}

#[test]
fn space_cache_roundtrips_livery_for_personal_and_team_spaces() {
    let dir = tempfile::tempdir().expect("tempdir");
    let scope = "https://api.puppyone.ai|user-1";
    let machines = vec![
        OrganizationMembership {
            id: "org-personal".into(),
            name: "Personal".into(),
            is_default: true,
            role: Some("owner".into()),
            can_manage_space: true,
            can_create_projects: true,
            plan_id: Some("free".into()),
            livery_family: Some(LiveryFamily::Stars),
            livery_seed: Some(2048),
        },
        OrganizationMembership {
            id: "org-team".into(),
            name: "Design Ops".into(),
            is_default: false,
            role: Some("member".into()),
            can_manage_space: false,
            can_create_projects: true,
            plan_id: Some("team".into()),
            livery_family: None,
            livery_seed: None,
        },
    ];
    cache::write(dir.path(), scope, &machines);

    let loaded = cache::read(dir.path(), scope).expect("cached machines");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].id, "org-personal");
    assert!(loaded[0].is_default);
    assert_eq!(loaded[0].livery_family, Some(LiveryFamily::Stars));
    assert_eq!(loaded[0].livery_seed, Some(2048));
    assert_eq!(
        loaded[0].livery(),
        LiverySpec {
            family: LiveryFamily::Stars,
            seed: 2048,
        }
    );
    assert_eq!(loaded[1].id, "org-team");
    assert_eq!(loaded[1].livery_family, None);
    assert_eq!(loaded[1].livery_seed, None);
}
