use super::*;

fn owner() -> Owner {
    Owner {
        account_id: "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f".into(),
        device_id: "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f".into(),
    }
}

#[test]
fn restored_grants_are_limited_by_this_servers_runtime_and_current_consent() {
    use super::super::access::FolderAccess;
    use std::sync::Arc;
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("code");
    std::fs::create_dir(&root).unwrap();
    let registry = Arc::new(Registry::new(temp.path().join("reg.json"), "deployment"));
    let owner = owner();
    let (folder, _) = registry
        .register(&owner, &root, "code", true, |id, _, _| Ok(id.to_owned()))
        .unwrap();
    registry
        .set_execution(
            &owner,
            &folder,
            Execution {
                agent: true,
                git: true,
                terminal: true,
            },
        )
        .unwrap();
    let mut shared = Shared {
        owner: Arc::new(Mutex::new(Some(owner.clone()))),
        registry,
        supported: FolderAccess::personal(true, false),
    };
    assert_eq!(
        shared.resolve(&folder).unwrap().capabilities,
        [Capability::Read, Capability::Write]
    );
    shared.supported = FolderAccess::personal(true, true);
    assert_eq!(shared.resolve(&folder).unwrap().capabilities.len(), 5);
    shared
        .registry
        .set_access(&owner, &folder, "code", false)
        .unwrap();
    assert_eq!(
        shared.resolve(&folder).unwrap().capabilities,
        [Capability::Read]
    );
    shared.supported = FolderAccess::default();
    assert!(shared.resolve(&folder).is_none());
}

/// A folder is shared once under one ID, runs nothing until allowed,
/// loses everything with editing, and is denied before the Cloud hears.
#[test]
fn a_shared_folder_keeps_its_id_and_its_consent_here() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    let registry = Registry::new(
        temp.path().join("reg.json"),
        "https://api.puppyone.ai/api/v1",
    );
    let owner = owner();
    let mut asked = Vec::new();
    assert!(
        registry
            .register(&owner, &root, "notes", true, |id, _, _| {
                asked.push(id.to_owned());
                Err("lost".into())
            })
            .is_err()
    );
    let (folder, _) = registry
        .register(&owner, &root, "notes", true, |id, _, _| {
            asked.push(id.to_owned());
            Ok(id.to_owned())
        })
        .unwrap();
    assert_eq!(asked, [folder.clone(), folder.clone()]);
    assert!(registry.has_active(&owner));
    assert_eq!(
        registry.resolve(&owner, &folder).unwrap().capabilities(),
        [Capability::Read, Capability::Write]
    );
    let all = Execution {
        terminal: true,
        git: true,
        agent: true,
    };
    registry.set_execution(&owner, &folder, all).unwrap();
    assert_eq!(
        registry
            .resolve(&owner, &folder)
            .unwrap()
            .capabilities()
            .len(),
        5
    );
    registry
        .set_access(&owner, &folder, "notes", false)
        .unwrap();
    assert_eq!(
        registry.resolve(&owner, &folder).unwrap().capabilities(),
        [Capability::Read]
    );
    assert!(registry.set_execution(&owner, &folder, all).is_err());
    // Denied here even when the Cloud cannot be told.
    assert!(
        registry
            .remove(&owner, &folder, || Err("offline".into()))
            .is_err()
    );
    assert!(registry.resolve(&owner, &folder).is_none());
    assert!(
        !std::fs::read_to_string(temp.path().join("reg.json"))
            .unwrap()
            .is_empty()
    );
    let git = root.join(".git");
    std::fs::create_dir(&git).unwrap();
    assert!(
        registry
            .register(&owner, &git, "x", false, |id, _, _| Ok(id.into()))
            .is_err()
    );
}

/// The mapping is this owner's alone and names no local path to the
/// Cloud. Widening a view-only folder back to editing gives editing
/// only, its running permissions asked for again; a link is never a
/// root, and a retry with other settings is refused. A lost removal
/// reply is asked again, and a revoked device loses every folder here
/// without a word to the Cloud.
#[test]
fn a_folder_is_this_owners_and_a_revoked_device_loses_it_here() {
    let temp = tempfile::tempdir().unwrap();
    let base = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = base.join("notes");
    std::fs::create_dir(&root).unwrap();
    let registry = Registry::new(base.join("reg.json"), "https://api.puppyone.ai/api/v1");
    let owner = owner();
    let other = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    // A link is not a folder to share.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&root, base.join("link")).unwrap();
        assert!(
            registry
                .register(&owner, &base.join("link"), "notes", false, |id, _, _| Ok(
                    id.into()
                ))
                .is_err()
        );
    }
    let mut told = Vec::new();
    assert!(
        registry
            .register(&owner, &root, "notes", false, |id, name, writable| {
                told.push(format!("{id} {name} {writable}"));
                Err("lost".into())
            })
            .is_err()
    );
    // Retried with other settings: refused.
    assert!(
        registry
            .register(&owner, &root, "notes", true, |id, _, _| Ok(id.into()))
            .is_err()
    );
    let (folder, _) = registry
        .register(&owner, &root, "notes", false, |id, _, _| Ok(id.into()))
        .unwrap();
    assert!(told.iter().all(|t| !t.contains(&*root.to_string_lossy())));
    for stranger in [
        Owner {
            account_id: other.into(),
            ..owner.clone()
        },
        Owner {
            device_id: other.into(),
            ..owner.clone()
        },
    ] {
        assert!(registry.resolve(&stranger, &folder).is_none());
    }
    let all = Execution {
        terminal: true,
        git: true,
        agent: false,
    };
    assert!(registry.set_execution(&owner, &folder, all).is_err());
    registry.set_access(&owner, &folder, "notes", true).unwrap();
    registry.set_execution(&owner, &folder, all).unwrap();
    assert_eq!(registry.list(&owner)[0].execution, all);
    registry
        .set_access(&owner, &folder, "notes", false)
        .unwrap();
    registry.set_access(&owner, &folder, "notes", true).unwrap();
    assert_eq!(
        registry.resolve(&owner, &folder).unwrap().capabilities(),
        [Capability::Read, Capability::Write]
    );
    // A lost removal reply: denied already, and asked again.
    let mut deletes = 0;
    assert!(
        registry
            .remove(&owner, &folder, || {
                deletes += 1;
                Err("lost".into())
            })
            .is_err()
    );
    assert!(registry.resolve(&owner, &folder).is_none());
    assert!(
        registry
            .remove(&owner, &folder, || {
                deletes += 1;
                Ok(())
            })
            .unwrap()
            .is_some()
    );
    assert_eq!(deletes, 2);
    // A revoked device loses every folder here, no request made.
    let again = base.join("again");
    std::fs::create_dir(&again).unwrap();
    let (kept, _) = registry
        .register(&owner, &again, "again", false, |id, _, _| Ok(id.into()))
        .unwrap();
    let elsewhere = Owner {
        device_id: other.into(),
        ..owner.clone()
    };
    assert!(registry.forget_device(&elsewhere).is_empty());
    assert_eq!(registry.forget_device(&owner), std::slice::from_ref(&again));
    assert!(registry.resolve(&owner, &kept).is_none());
    assert!(!registry.has_active(&owner));
}

#[test]
fn personal_access_keeps_identity_and_cannot_grant_a_sibling_or_revoked_folder() {
    let dir = tempfile::tempdir().unwrap();
    let reg = Registry::new(dir.path().join("folders.json"), "desktop");
    let user = owner();
    let create = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        reg.register(&user, &path, name, false, |id, _, _| Ok(id.to_owned()))
            .unwrap()
            .0
    };
    let project = create("project");
    let notes = create("notes");
    let mut wrong = user.clone();
    wrong.account_id = "another".into();
    assert!(reg.enable_owner_path(&wrong, &project).is_err());
    assert!(reg.enable_owner_path(&user, "project").is_err());
    reg.enable_owner_path(&user, &project).unwrap();
    reg.enable_owner_path(&user, &project).unwrap();
    assert_eq!(
        reg.resolve(&user, &project).unwrap().capabilities(),
        [Capability::Read, Capability::Write, Capability::Agent]
    );
    assert_eq!(
        reg.resolve(&user, &notes).unwrap().capabilities(),
        [Capability::Read]
    );
    reg.remove(&user, &project, || Ok(())).unwrap();
    assert!(reg.enable_owner_path(&user, &project).is_err());
    std::fs::remove_dir(dir.path().join("notes")).unwrap();
    assert!(reg.enable_owner_path(&user, &notes).is_err());
}

#[test]
fn home_retries_one_id_and_respects_partial_and_removed_folders() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let file = root.join("registry.json");
    let registry = || Registry::new(file.clone(), "cloud").with_home(&root);
    let owner = owner();
    let mut pending = String::new();
    assert!(
        registry()
            .register_home(&owner, true, |id| {
                pending = id.to_string();
                Err("lost reply".into())
            })
            .is_err()
    );
    assert!(registry().list(&owner).is_empty());
    let (id, _) = registry()
        .register_home(&owner, true, |id| Ok(id == pending))
        .unwrap()
        .unwrap();
    assert_eq!(id, pending);
    registry().remove(&owner, &id, || Ok(())).unwrap();
    assert!(
        registry()
            .register_home(&owner, true, |_| panic!())
            .unwrap()
            .is_none()
    );
    let (next, _) = registry()
        .register_home(&owner, false, |_| Ok(true))
        .unwrap()
        .unwrap();
    assert_ne!(id, next);

    let scoped = Registry::new(root.join("scoped.json"), "cloud").with_home(&root);
    let site = root.join("site");
    std::fs::create_dir(&site).unwrap();
    let (id, _) = scoped
        .register(&owner, &site, "Home", false, |id, _, _| Ok(id.into()))
        .unwrap();
    assert!(
        scoped
            .register_home(&owner, true, |_| panic!())
            .unwrap()
            .is_none()
    );
    scoped.remove(&owner, &id, || Ok(())).unwrap();
    assert!(
        scoped
            .register_home(&owner, true, |_| panic!())
            .unwrap()
            .is_none()
    );
    assert!(
        Registry::new(root.join("guest.json"), "cloud")
            .register_home(&owner, true, |_| panic!())
            .is_err()
    );
}
