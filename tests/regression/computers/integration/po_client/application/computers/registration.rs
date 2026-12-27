use super::*;
use crate::server_access::connections::runtime;

/// The Server borrows the person only as far as they allow: it hears
/// whether PuppyOne compute may bill them, and a model token is asked
/// for as that person (their credential stays in the App) only while
/// Payments is on, and only for the person still signed in.
#[test]
fn the_server_gets_a_model_token_for_the_signed_in_person_only_as_they_allow() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let (broker, _) =
        crate::cloud_access::account::responding_account_fixture(Arc::new(move |request| {
            seen.lock()
                .unwrap()
                .push(format!("{} {}", request.method, request.path));
            Ok(json!({"token": "pmt1.person", "expires_at": 4_000_000_000u64}))
        }));
    let binding = broker.signed_in_binding().unwrap();
    let account: Account = Arc::new(Mutex::new(Some((broker, binding.clone()))));
    let payments = Arc::new(AtomicBool::new(false));
    let allowed = payments.clone();
    let handler = callbacks(account.clone(), Arc::new(move || allowed.load(SeqCst)));
    let ask = |method: &str, params: Value| runtime().block_on(handler(method.into(), params));
    let user = json!({"user_id": binding.user});

    assert_eq!(ask("session", json!({})).unwrap()["payments"], false);
    assert!(ask("modelToken", user.clone()).is_err());
    assert!(asked.lock().unwrap().is_empty());

    payments.store(true, SeqCst);
    assert_eq!(ask("session", json!({})).unwrap()["payments"], true);
    assert_eq!(
        ask("modelToken", user.clone()).unwrap()["token"],
        "pmt1.person"
    );
    assert_eq!(
        *asked.lock().unwrap(),
        vec!["POST /ai/model-tokens".to_owned()]
    );
    // Never for someone else, and never once signed out.
    assert!(ask("modelToken", json!({"user_id": "someone-else"})).is_err());
    *account.lock().unwrap() = None;
    assert!(ask("modelToken", user).is_err());
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn recovery_requires_a_unique_personal_registration_or_verified_absence() {
    let id = json!("ABCD");
    let row = json!({"id":"abcd", "state":"active"});
    let check = |value: Value| verified_registration(&value, &id);
    assert_eq!(check(json!({"devices":[row]})), Ok(true));
    assert_eq!(check(json!({"devices":[]})), Ok(false));
    assert!(check(json!({"devices":[row,row]})).is_err());
    assert!(
        check(json!({"devices":[{"id":"abcd","state":"active","managed_by":"cloud"}]})).is_err()
    );
    assert!(check(json!({"devices":[{}]})).is_err());
    assert!(check(json!({})).is_err());
}

#[test]
fn delegation_tracks_the_session_and_only_registration_can_use_the_broker() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let received = seen.clone();
    let (broker, _) =
        crate::cloud_access::account::responding_account_fixture(Arc::new(move |request| {
            received
                .lock()
                .unwrap()
                .push((request.method.clone(), request.path.clone()));
            Ok(json!({"registered":true}))
        }));
    let binding = broker.signed_in_binding().unwrap();
    let account: Account = Arc::new(Mutex::new(Some((broker, binding))));
    let handler = callbacks(account, Arc::new(|| false));
    let ask = |method: &str, params: Value| runtime().block_on(handler(method.into(), params));
    let session = ask("session", json!({})).unwrap();
    let route = "/hosts/devices";
    for field in ["user_id", "session_generation", "api_base_url"] {
        let mut stale = session.clone();
        stale[field] = "changed".into();
        assert!(ask("api", json!({"expected":stale,"route":route})).is_err());
        assert!(ask("verifyRegistration", json!({"expected":stale})).is_err());
    }
    assert!(ask("verifyRegistration", json!({})).is_err());
    for invalid in [
        "/hosts",
        "/hosts/devices/",
        "/hosts/devices/invalid",
        "/hosts/devices/12345678-1234-1234-1234-123456789abc/other",
        "/hosts/devices-other/12345678-1234-1234-1234-123456789abc",
    ] {
        assert!(ask("api", json!({"expected":session,"route":invalid})).is_err());
    }
    assert!(
        ask(
            "api",
            json!({"expected":session,"route":route,"init":{"method":"PUT"}})
        )
        .is_err()
    );
    assert!(seen.lock().unwrap().is_empty());
    let folder = "/hosts/devices/12345678-1234-1234-1234-123456789abc/folders/12345678-1234-1234-1234-123456789abc";
    ask(
        "api",
        json!({"expected":session,"route":folder,"init":{"method":"PATCH"}}),
    )
    .unwrap();
    ask("api", json!({"route":route})).unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            (http::Method::PATCH, folder.to_owned()),
            (http::Method::GET, route.to_owned()),
        ]
    );
}
