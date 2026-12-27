use super::*;
use crate::cloud_access::account::model::ApiRequest;
use serde_json::{Value, json};
use std::sync::Mutex;

struct FakeTransport(Mutex<Result<Value, services::Error>>);

impl services::Transport for FakeTransport {
    fn request(&self, _request: ApiRequest) -> services::Result<Value> {
        self.0.lock().unwrap().clone()
    }
}

pub(super) fn client_returning(result: Result<Value, services::Error>) -> services::Client {
    services::Client::new(Arc::new(FakeTransport(Mutex::new(result))))
}

#[test]
fn ensure_discover_finish_and_error_preserve_prior_machines() {
    let mut store = OrganizationStore::new(None);
    assert_eq!(store.status(), Status::SignedOut);

    let ok_client = client_returning(Ok(json!([
        {"id": "org-personal", "name": "Personal", "is_default": true, "role": "owner", "can_manage_space": true, "can_create_projects": true},
        {"id": "org-team", "name": "Design", "is_default": false, "role": "member", "can_manage_space": false, "can_create_projects": true}
    ])));
    let step = store.ensure(
        true,
        true,
        false,
        false,
        Some(("auth-1".into(), "scope-1".into(), ok_client.clone())),
    );
    assert!(step.notify);
    assert_eq!(store.status(), Status::Loading);
    let done = step.job.expect("discovery job").run();
    assert!(store.finish(done));
    assert_eq!(store.status(), Status::Ready);
    assert_eq!(store.organizations().len(), 2);
    assert_eq!(store.organizations()[0].id, "org-personal");

    // Second ensure without retry is a no-op once answered.
    let idle = store.ensure(
        true,
        true,
        false,
        false,
        Some(("auth-1".into(), "scope-1".into(), ok_client)),
    );
    assert!(!idle.notify && idle.job.is_none());

    // A failing retry reports Error while keeping last known machines.
    let err_client = client_returning(Err(services::Error::Unavailable));
    let retry = store.ensure(
        true,
        true,
        true,
        false,
        Some(("auth-1".into(), "scope-1".into(), err_client)),
    );
    let done = retry.job.expect("retry job").run();
    assert!(store.finish(done));
    assert_eq!(store.status(), Status::Error);
    assert_eq!(store.organizations().len(), 2);

    // Sign-out clears authority and machines.
    let out = store.ensure(true, true, false, true, None);
    assert!(out.notify && out.job.is_none());
    assert_eq!(store.status(), Status::SignedOut);
    assert!(store.organizations().is_empty());
}

fn read(
    store: &mut OrganizationStore,
    owner: &str,
    result: services::Result<Value>,
) -> OrganizationsDone {
    store
        .ensure(
            true,
            true,
            true,
            false,
            Some((
                owner.into(),
                "same-account".into(),
                client_returning(result),
            )),
        )
        .job
        .unwrap()
        .run()
}

fn directory() -> Value {
    json!([{"id":"home", "name":"Home", "is_default":true, "can_create_projects":true}])
}

#[test]
fn only_the_active_login_and_latest_membership_read_can_publish_or_retry() {
    let mut store = OrganizationStore::new(None);
    let retired = read(&mut store, "first", Ok(directory()));
    let denied = read(&mut store, "first", Err(services::Error::Status(403)));
    let update = store.apply(denied).unwrap();
    assert_eq!(update.retry, None);
    assert!(store.project_memberships().unwrap().is_empty());
    assert!(store.apply(retired).is_none());
    let unavailable = read(&mut store, "first", Err(services::Error::Status(503)));
    let ticket = store.apply(unavailable).unwrap().retry.unwrap();
    assert!(store.project_memberships().unwrap().is_empty());
    assert!(store.retry_current(ticket));
    let accepted = read(&mut store, "first", Ok(directory()));
    assert!(!store.retry_current(ticket));
    assert!(store.apply(accepted).unwrap().refresh_projects);
    assert_eq!(store.project_memberships().unwrap().len(), 1);
    let old = read(&mut store, "first", Ok(directory()));
    store.ensure(false, false, false, true, None);
    let next = read(&mut store, "second", Err(services::Error::Unavailable));
    assert!(store.apply(old).is_none());
    assert!(store.apply(next).unwrap().retry.is_some());
    assert!(store.project_memberships().is_none());
    assert!(store.organizations().is_empty());
}

#[test]
fn a_late_membership_reply_cannot_repopulate_a_disabled_session() {
    let mut store = OrganizationStore::new(None);
    let blocked = read(&mut store, "session", Err(services::Error::Status(410)));
    assert!(store.apply(blocked).unwrap().retry.is_none());
    let old = read(&mut store, "session", Ok(directory()));
    store.ensure(true, false, false, false, None);
    assert!(!store.finish(old));
    assert_eq!(store.status(), Status::SignedOut);
}

#[test]
fn a_cached_org_is_for_navigation_only_and_same_login_reentry_needs_a_new_scope() {
    let mut store = OrganizationStore::new(None);
    let fresh = read(&mut store, "login", Ok(directory()));
    assert!(store.finish(fresh));
    let original = store.creation_scope("home").unwrap();
    assert!(store.active_for_creation().is_some());
    let unchanged = read(&mut store, "login", Ok(directory()));
    assert!(store.finish(unchanged));
    assert!(original.current());

    let error = read(&mut store, "login", Err(services::Error::Status(503)));
    assert!(store.finish(error));
    assert_eq!(store.active_organization().unwrap().id, "home");
    assert!(store.active_for_creation().is_none());
    assert!(!original.current());
    let rejoin = read(&mut store, "login", Ok(directory()));
    assert!(store.finish(rejoin));
    let returned = store.creation_scope("home").unwrap();
    assert!(returned.current() && !original.current());

    let mut unavailable = directory();
    unavailable[0]["can_create_projects"] = json!(false);
    let denied = read(&mut store, "login", Ok(unavailable));
    assert!(store.finish(denied));
    assert!(!returned.current());
    let pending = read(&mut store, "other login", Ok(directory()));
    assert!(store.active_organization().is_some());
    assert!(store.active_for_creation().is_none());
    assert!(store.finish(pending));
    assert!(store.active_for_creation().is_some());
    assert!(!returned.current());
}
