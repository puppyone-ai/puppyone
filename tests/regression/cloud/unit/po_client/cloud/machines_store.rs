use super::*;
use crate::cloud::auth::model::ApiRequest;
use serde_json::{Value, json};
use std::sync::Mutex;

struct FakeTransport(Mutex<Result<Value, services::Error>>);

impl services::Transport for FakeTransport {
    fn request(&self, _request: ApiRequest) -> services::Result<Value> {
        self.0.lock().unwrap().clone()
    }
}

fn client_returning(result: Result<Value, services::Error>) -> services::Client {
    services::Client::new(Arc::new(FakeTransport(Mutex::new(result))))
}

#[test]
fn ensure_discover_finish_and_error_preserve_prior_machines() {
    let mut store = CloudMachinesCore::new(None);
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
    assert_eq!(store.machines().len(), 2);
    assert_eq!(store.machines()[0].id, "org-personal");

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
    assert_eq!(store.machines().len(), 2);

    // Sign-out clears authority and machines.
    let out = store.ensure(true, true, false, true, None);
    assert!(out.notify && out.job.is_none());
    assert_eq!(store.status(), Status::SignedOut);
    assert!(store.machines().is_empty());
}

#[test]
fn active_organization_is_a_membership_not_a_creation_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = CloudMachinesCore::new(Some(tmp.path().to_owned()));
    let memberships = json!([
        {"id":"a","name":"Personal","is_default":true,"can_create_projects":true},
        {"id":"b","name":"Read only","is_default":false,"can_create_projects":false}
    ]);
    let load = |store: &mut CloudMachinesCore, auth: &str, scope: &str, orgs: Value| {
        let step = store.ensure(
            true,
            true,
            true,
            false,
            Some((auth.into(), scope.into(), client_returning(Ok(orgs)))),
        );
        assert!(store.finish(step.job.unwrap().run()));
    };
    load(&mut store, "one", "account", memberships.clone());
    assert_eq!(store.active_organization().unwrap().id, "a");
    assert!(!store.select_organization("one", "unknown"));
    assert!(store.select_organization("one", "b"));
    assert!(!store.active_organization().unwrap().can_create_projects);
    store.ensure(true, true, false, true, None);
    assert!(store.active_organization().is_none());
    let mut store = CloudMachinesCore::new(Some(tmp.path().to_owned()));
    load(&mut store, "two", "another-account", memberships.clone());
    assert_eq!(store.active_organization().unwrap().id, "a");
    load(&mut store, "three", "account", memberships.clone());
    assert_eq!(store.active_organization().unwrap().id, "b");
    assert!(!store.select_organization("one", "a"));
    load(&mut store, "three", "account", json!([memberships[0]]));
    assert_eq!(store.active_organization().unwrap().id, "a");
    assert!(!store.select_organization("three", "b"));
    load(&mut store, "three", "account", memberships.clone());
    assert_eq!(store.active_organization().unwrap().id, "a");
    // Discovery normally provisions a missing default. Also cover an empty
    // authoritative response without the transport's default-space fallback.
    assert!(store.finish(MachinesDone {
        epoch: store.epoch,
        authority: "three".into(),
        scope: "account".into(),
        result: Ok(Vec::new()),
    }));
    assert!(store.active_organization().is_none());
}
