use super::*;
use crate::cloud_access::account::{Error, responding_account_fixture};
use serde_json::json;
use std::sync::atomic::{AtomicU16, Ordering};

fn setup() -> (Arc<Broker>, Binding, Arc<AtomicU16>, Arc<AtomicU16>) {
    let (org_reply, list_reply) = (Arc::new(AtomicU16::new(200)), Arc::new(AtomicU16::new(200)));
    let org = org_reply.clone();
    let list = list_reply.clone();
    let (broker, _) = responding_account_fixture(Arc::new(move |req| {
        let status = match req.path.as_str() {
            "/organizations/" => org.load(Ordering::Relaxed),
            "/projects/" => list.load(Ordering::Relaxed),
            _ => panic!("unexpected request {}", req.path),
        };
        if status != 200 {
            return Err(Error::Http(status));
        }
        if req.path == "/organizations/" {
            return Ok(
                json!({"data":[{"id":"org","name":"Personal","is_default":true,"can_create_projects":true}]}),
            );
        }
        if req.method == http::Method::POST {
            assert_eq!(req.idempotency_key.as_deref(), Some("idempotent"));
            assert_eq!(req.body.as_ref().unwrap()["org_id"], "org");
            return Ok(
                json!({"data":{"id":"computer-b","name":"New","org_id":"org","capabilities":["project.delete"]}}),
            );
        }
        Ok(json!({"data":[{"id":"computer-a","name":"Old","org_id":"org"}]}))
    }));
    let binding = broker.signed_in_binding().unwrap();
    (broker, binding, org_reply, list_reply)
}

fn input(organization: Option<&str>) -> NewComputer<'_> {
    NewComputer {
        organization,
        operation: "idempotent",
        name: "New",
        shape: "imacg3",
        color: "#aaffcc",
    }
}

#[test]
fn coalesces_refresh_fences_late_results_and_recovers_after_revocation() {
    let (broker, login, membership, projects) = setup();
    let path = tempfile::tempdir().unwrap();
    let mut directory = CloudDirectory::new(Some(path.path().into()));
    let read = directory.begin(&broker, &login).unwrap();
    for _ in 0..3 {
        assert!(directory.begin(&broker, &login).is_none());
    }
    let again = directory.finish(read.run()).unwrap().retry.unwrap();
    assert!(again.after.is_zero());
    assert_eq!(directory.rows().len(), 1);
    projects.store(503, Ordering::Relaxed);
    let response = directory.begin(&broker, &login).unwrap().run();
    assert!(!directory.retry_current(&again));
    let retry = directory.finish(response).unwrap().retry.unwrap();
    assert_eq!(retry.after, Duration::from_secs(3));
    assert_eq!(directory.rows().len(), 1);
    for status in [403, 503, 200] {
        projects.store(status, Ordering::Relaxed);
        let response = directory.begin(&broker, &login).unwrap().run();
        let update = directory.finish(response).unwrap();
        assert_eq!(directory.rows().len(), usize::from(status == 200));
        assert_eq!(update.retry.is_some(), status == 503);
    }
    membership.store(403, Ordering::Relaxed);
    let response = directory.begin(&broker, &login).unwrap().run();
    assert_eq!(
        directory.finish(response).unwrap().failure,
        Some(ListingFailure::Denied)
    );
    assert!(directory.rows().is_empty());
    assert!(directory.organizations().is_empty());
    assert!(!path.path().join("cloud-spaces.v1.json").exists());
    membership.store(200, Ordering::Relaxed);
    let late = directory.begin(&broker, &login).unwrap().run();
    directory.reset();
    assert!(directory.finish(late).is_none());
    assert!(directory.rows().is_empty());
}

#[test]
fn creation_binds_org_and_login_and_survives_a_preexisting_read_without_duplicate_rows() {
    let (broker, login, _, _) = setup();
    let mut directory = CloudDirectory::new(None);
    let read = directory.begin(&broker, &login).unwrap();
    assert!(
        directory
            .prepare_create(&broker, &login, input(None))
            .is_none()
    );
    directory.finish(read.run()).unwrap();
    for wrong in ["", "other"] {
        assert!(
            directory
                .prepare_create(&broker, &login, input(Some(wrong)))
                .is_none()
        );
    }
    let stale = directory.begin(&broker, &login).unwrap().run();
    for org in [None, Some("org")] {
        let result = directory
            .prepare_create(&broker, &login, input(org))
            .unwrap()
            .run()
            .unwrap();
        assert_eq!(directory.publish(result).as_deref(), Some("computer-b"));
    }
    assert!(directory.finish(stale).is_none());
    assert_eq!(directory.rows().len(), 2);
    assert!(directory.rows()[0].entry.can_delete);
    let late = directory
        .prepare_create(&broker, &login, input(None))
        .unwrap()
        .run()
        .unwrap();
    directory.reset();
    assert!(directory.publish(late).is_none());
    assert!(directory.rows().is_empty());
}

fn space(id: &str, is_default: bool, can_create_projects: bool) -> OrganizationMembership {
    OrganizationMembership {
        id: id.into(),
        name: id.into(),
        is_default,
        can_create_projects,
        ..Default::default()
    }
}

#[test]
fn a_new_computer_goes_to_the_own_space_first() {
    let spaces = [space("team", false, true), space("me", true, true)];
    assert_eq!(
        super::super::projects::default_destination(&spaces).map(|s| s.id.as_str()),
        Some("me")
    );
}

#[test]
fn picker_only_suggests_an_unambiguous_writable_destination_for_a_new_selection() {
    use super::super::projects::{CreationDestinations, creatable_organizations};
    let mut spaces = [
        space("a", true, true),
        space("b", false, true),
        space("b", false, false),
        space(" a", false, true),
        space("c", false, true),
    ];
    let allowed = CreationDestinations::from_memberships(&spaces);
    assert_eq!(allowed.selection(None), None);
    assert_eq!(allowed.selection(Some("b")), None);
    assert_eq!(allowed.selection(Some("c")), Some("c"));
    assert_eq!(
        creatable_organizations(&spaces),
        [("a".into(), "a".into()), ("c".into(), "c".into())]
    );
    spaces[4].can_create_projects = false;
    let allowed = CreationDestinations::from_memberships(&spaces);
    assert_eq!(allowed.selection(None), Some("a"));
    assert_eq!(allowed.selection(Some("c")), None);
    assert_eq!(allowed.selection(Some("")), None);
    assert!(destination(&spaces, None).is_none());
}

#[test]
fn creation_never_redirects_to_another_organization() {
    let spaces = [
        space("me", true, false),
        space("viewer", false, false),
        space("team", false, true),
    ];
    assert!(super::super::projects::default_destination(&spaces).is_none());
    for unavailable in ["me", "viewer", "removed", ""] {
        assert!(destination(&spaces, Some(unavailable)).is_none());
    }
    assert_eq!(destination(&spaces, Some("team")).unwrap().id, "team");
    assert!(super::super::projects::default_destination(&[]).is_none());
    let duplicate = [space("one", true, true), space("two", true, true)];
    assert!(super::super::projects::default_destination(&duplicate).is_none());
}

#[test]
fn removing_one_project_keeps_other_leases_and_readmission_does_not_revive_a_handle() {
    let (broker, login, _, _) = setup();
    let mut directory = CloudDirectory::new(None);
    let response = directory.begin(&broker, &login).unwrap().run();
    directory.finish(response).unwrap();
    let create = || input(Some("org"));
    let new = directory
        .prepare_create(&broker, &login, create())
        .unwrap()
        .run()
        .unwrap();
    let id = directory.publish(new).unwrap();
    let stay = directory.lease("computer-a").unwrap();
    let old = directory.lease(&id).unwrap();
    let original = directory.admission(&id).unwrap().to_owned();
    assert!(directory.admitted_lease(&id, &original).is_some());
    assert!(directory.admitted_lease("computer-a", &original).is_none());
    let response = directory.begin(&broker, &login).unwrap().run();
    directory.finish(response).unwrap();
    assert!(!stay.is_cancelled());
    assert!(old.is_cancelled());
    assert!(directory.lease(&id).is_none());
    let new = directory
        .prepare_create(&broker, &login, create())
        .unwrap()
        .run()
        .unwrap();
    assert_eq!(directory.publish(new).as_deref(), Some(id.as_str()));
    assert!(!directory.lease(&id).unwrap().is_cancelled());
    assert_ne!(directory.admission(&id).unwrap(), original);
    assert!(directory.admitted_lease(&id, &original).is_none());
    assert!(old.is_cancelled());
    directory.reset();
    assert!(stay.is_cancelled());
}

#[test]
fn response_creation_and_retry_are_local_to_the_directory_which_started_them() {
    let (broker, login, _, projects) = setup();
    let mut left = CloudDirectory::new(None);
    let mut right = CloudDirectory::new(None);
    let read = left.begin(&broker, &login).unwrap();
    let other = right.begin(&broker, &login).unwrap();
    assert!(right.finish(read.run()).is_none());
    right.finish(other.run()).unwrap();
    let failed = right.begin(&broker, &login).unwrap();
    projects.store(503, Ordering::Relaxed);
    let retry = right.finish(failed.run()).unwrap().retry.unwrap();
    assert!(!left.retry_current(&retry));
    let new_computer = right.prepare_create(&broker, &login, input(None)).unwrap();
    projects.store(200, Ordering::Relaxed);
    assert!(left.publish(new_computer.run().unwrap()).is_none());
    assert!(left.rows().is_empty());
    assert!(left.lease("").is_none());
}

#[test]
fn a_completed_creation_cannot_publish_from_a_cached_or_replaced_membership() {
    for recover in [false, true] {
        let (broker, login, membership, _) = setup();
        let mut directory = CloudDirectory::new(None);
        let refresh = |status, directory: &mut CloudDirectory| {
            membership.store(status, Ordering::Relaxed);
            let done = directory.begin(&broker, &login).unwrap().run();
            directory.finish(done).unwrap();
        };
        refresh(200, &mut directory);
        let result = directory
            .prepare_create(&broker, &login, input(None))
            .unwrap()
            .run()
            .unwrap();
        refresh(503, &mut directory);
        assert_eq!(directory.rows().len(), 1);
        assert!(!directory.creation_available());
        if recover {
            refresh(200, &mut directory);
            assert!(directory.creation_available());
        }
        assert!(directory.publish(result).is_none());
        assert_eq!(directory.rows().len(), 1);
    }
}
