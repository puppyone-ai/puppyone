use super::*;
use core::prelude::v1::test;

#[test]
fn host_status_distinguishes_explicit_support_from_legacy_sandbox_detection() {
    let status = |value| {
        serde_json::from_value::<LocalServerStatus>(value)
            .unwrap()
            .access()
    };
    assert!(!status(json!({})).execution.agent);
    assert!(!status(json!({"sandbox": "unknown"})).execution.terminal);
    assert!(status(json!({"sandbox": "seatbelt"})).execution.git);
    let files = status(json!({"sandbox": "seatbelt", "supported": {"read": true}}));
    assert!(files.read);
    assert!(!files.write);
    assert_eq!(files.execution, Execution::default());
}

/// Starting at login says so when the setting cannot be changed.
#[cfg(target_os = "macos")]
#[test]
fn starting_at_login_says_when_it_cannot_be_changed() {
    crate::localization::set_current("en");
    let home = tempfile::tempdir().unwrap();
    let program = std::path::Path::new("/Applications/PuppyOne.app/x");
    let works = po_server_runtime::process::Autostart::new(home.path(), program);
    assert_eq!(start_at_login(&works, true), None);
    assert_eq!(start_at_login(&works, false), None);
    // Where the login entry cannot be written.
    let blocked = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(blocked.path().join("Library")).unwrap();
    std::fs::write(blocked.path().join("Library/LaunchAgents"), "not a folder").unwrap();
    let refused = po_server_runtime::process::Autostart::new(blocked.path(), program);
    let failure = start_at_login(&refused, true).unwrap();
    assert_eq!(
        crate::localization::t(failure),
        "Unable to change this setting."
    );
}

/// The Host borrows the person only as far as they allow: it hears
/// whether PuppyOne compute may bill them, and a model token is asked
/// for as that person (their credential stays in the App) only while
/// Payments is on, and only for the person still signed in.
#[test]
fn the_host_gets_a_model_token_for_the_signed_in_person_only_as_they_allow() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let (broker, _) =
        po_client::cloud_access::account::responding_account_fixture(Arc::new(move |request| {
            seen.lock()
                .unwrap()
                .push(format!("{} {}", request.method, request.path));
            Ok(json!({"token": "pmt1.person", "expires_at": 4_000_000_000u64}))
        }));
    let binding = broker.signed_in_binding().unwrap();
    let account: Account = Arc::new(Mutex::new(Some((broker, binding.clone()))));
    let payments = Arc::new(AtomicBool::new(false));
    let allowed = payments.clone();
    let handler = desktop(account.clone(), Arc::new(move || allowed.load(SeqCst)));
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

/// A status read answered after a newer status event never takes its
/// place: "1 folder shared" stays, not "Not sharing" from before.
#[gpui::test]
fn a_status_event_newer_than_an_outstanding_read_stands(cx: &mut gpui::TestAppContext) {
    let link = cx.update(global);
    link.update(cx, |l, cx| {
        let since = l.status_events;
        l.event(
            "status",
            json!({"state": "online", "deviceId": "d", "paused": false,
                    "folders": [{"folderId": "notes", "name": "Notes", "writable": false,
                        "rootPath": "/n"}]}),
            cx,
        );
        l.read_status(
            since,
            LocalServerStatus {
                state: "off".into(),
                ..Default::default()
            },
        );
        let status = l.status.as_ref().unwrap();
        assert_eq!(status.state, "online");
        assert_eq!(status.folders.len(), 1);
        // A read asked for after it applies.
        let now = l.status_events;
        l.read_status(
            now,
            LocalServerStatus {
                state: "offline".into(),
                ..Default::default()
            },
        );
        assert_eq!(l.status.as_ref().unwrap().state, "offline");
    });
}

#[test]
fn only_a_signed_in_personal_desktop_can_upgrade_its_registration() {
    let mut status: LocalServerStatus = serde_json::from_value(serde_json::json!({
        "personalOwner": true, "deployment":"https://example.test/api/v1",
        "active":{"accountId":"me", "deviceId":"desktop"},
        "supported":{"read":true,"write":true,"execution":{"agent":true}}
    }))
    .unwrap();
    let api = "https://example.test/api/v1";
    assert!(status.owner_matches(api, "me"));
    assert!(!status.owner_matches(api, "other"));
    assert!(!status.owner_matches("https://different.test", "me"));
    status.paused = true;
    assert!(!status.owner_matches(api, "me"));
    status.paused = false;
    status.personal_owner = false;
    assert!(!status.owner_matches(api, "me"));
    status.personal_owner = true;
    status.supported = None;
    status.sandbox = Some("seatbelt".into());
    assert!(!status.owner_matches(api, "me"));
}

#[gpui::test]
fn only_the_bound_local_host_can_identify_this_computer(cx: &mut gpui::TestAppContext) {
    let (broker, _) =
        po_client::cloud_access::account::responding_account_fixture(Arc::new(|_| panic!()));
    let binding = broker.signed_in_binding().unwrap();
    let link = cx.update(global);
    link.update(cx, |l, _| {
        *l.account.lock().unwrap() = Some((broker, binding.clone()));
        let status = |api: &str, user: &str| {
            serde_json::from_value::<LocalServerStatus>(json!({
                "deployment": api, "deviceId":"live-transport", "paused":true,
                "registered":{"accountId":user, "deviceId":"Here"},
                "previousRegistration":{"accountId":user, "deviceId":"Older"}
            }))
            .unwrap()
        };
        let api = binding.environment.api();
        l.status = Some(status(api, "another"));
        assert_eq!(l.local_machine(Some(&binding)), Default::default());
        l.status = Some(status("another-environment", &binding.user));
        assert_eq!(l.local_machine(Some(&binding)), Default::default());
        l.status = Some(status(api, &binding.user));
        let local = l.local_machine(Some(&binding));
        assert!(local.contains("HERE") && local.contains("older"));
        assert!(!local.contains("live-transport"));
        let mut next = binding.clone();
        next.epoch += 1;
        assert!(l.local_machine(Some(&next)).resolving);
        let profile = uuid::Uuid::new_v4();
        l.status.as_mut().unwrap().machine_id = Some(profile);
        assert_eq!(l.local_machine(None).device_id, Some(profile));
        assert!(l.local_machine(None).current.is_none());
        let s = l.status.as_mut().unwrap();
        s.previous_registration.as_mut().unwrap().account_id = "another".into();
        assert!(!l.local_machine(Some(&binding)).contains("older"));
        *l.account.lock().unwrap() = None;
        let detached = l.local_machine(Some(&binding));
        assert_eq!(detached.device_id, Some(profile));
        assert!(detached.resolving && detached.current.is_none());
    });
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
fn disconnected_host_is_not_a_complete_empty_inventory() {
    use crate::features::computers::status_reporter::StatusSource;
    let statuses = LocalServerStatuses::default();
    assert!(
        po_client::server_access::connections::runtime()
            .block_on(statuses.snapshot())
            .is_none()
    );
}
