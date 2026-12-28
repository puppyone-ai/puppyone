use super::*;
use crate::cloud_access::account::{responding_account_fixture, sign_in_again};
use serde_json::json;
use std::sync::Mutex;

fn fixture() -> (CloudProject, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(vec![]));
    let record = log.clone();
    let (broker, _) = responding_account_fixture(Arc::new(move |req| {
        record
            .lock()
            .unwrap()
            .push(format!("{} {}", req.method, req.path));
        Ok(match req.method.as_str() {
            "GET" => json!({"workspace":{"sandbox":{"settings":{"screen_stream":true}}}}),
            "PUT" => json!({"settings":{"screen_stream":false}}),
            _ => panic!("unexpected operation"),
        })
    }));
    let login = broker.signed_in_binding().unwrap();
    (
        CloudProject::new(broker, login, "p".into(), Cancellation::default()),
        log,
    )
}

#[test]
fn inspect_never_opens_a_workspace_and_only_loaded_settings_can_be_changed() {
    let (project, log) = fixture();
    assert_eq!(
        project.screen(ScreenLookup::Inspect).unwrap().project_id(),
        "p"
    );
    let original = project.settings().unwrap();
    assert!(original.value().stream_enabled());
    let saved = original.update(ComputerSetting::Stream, false).unwrap();
    assert!(!saved.value().stream_enabled());
    assert_eq!(
        log.lock().unwrap().as_slice(),
        [
            "GET /projects/p/workbench",
            "GET /projects/p/workbench",
            "PUT /projects/p/workbench/sandbox"
        ]
    );
}

#[test]
fn account_round_trip_never_reactivates_a_confirmation_for_the_same_project() {
    let (project, log) = fixture();
    let loaded = project.settings().unwrap();
    let old = project.login.clone();
    sign_in_again(&project.broker, &old.user);
    assert!(!project.matches(&old, "p"));
    assert!(
        loaded
            .update(ComputerSetting::IsolatedAgents, true)
            .is_err()
    );
    assert!(project.history_page(None).is_err());
    assert!(project.settings().is_err());
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn removal_during_the_read_discards_the_response_even_if_the_project_returns() {
    let lease = Cancellation::default();
    let cancel = lease.clone();
    let (broker, _) = responding_account_fixture(Arc::new(move |_| {
        cancel.cancel();
        Ok(json!({"workspace":{"sandbox":{}}}))
    }));
    let current = || broker.signed_in_binding().unwrap();
    let first = CloudProject::new(broker.clone(), current(), "p".into(), lease.child());
    assert!(first.settings().is_err());
    let next = CloudProject::new(
        broker.clone(),
        current(),
        "p".into(),
        Cancellation::default(),
    );
    assert!(next.settings().is_ok());
    assert!(!first.matches(&current(), "p"));
}

#[test]
fn retiring_the_page_also_retires_workers_and_cached_actions() {
    let (project, log) = fixture();
    let pending = project.clone();
    let loaded = project.settings().unwrap();
    project.retire();
    assert!(pending.open(|_| {}).is_err());
    assert!(pending.screen(ScreenLookup::Wake).is_err());
    assert!(loaded.update(ComputerSetting::Stream, false).is_err());
    assert!(pending.version("old").is_err());
    assert_eq!(log.lock().unwrap().len(), 1);
}
