use super::*;
use core::prelude::v1::test;
use serde_json::json;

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
fn disconnected_host_is_not_a_complete_empty_inventory() {
    use crate::features::computers::status_reporter::StatusSource;
    let statuses = LocalServerStatuses::default();
    assert!(
        po_client::server_access::connections::runtime()
            .block_on(statuses.snapshot())
            .is_none()
    );
}

#[gpui::test]
fn an_explicit_opt_out_takes_effect_while_login_is_being_revalidated(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::cloud::account;
    cx.update(|cx| {
        account::install_signed_in_fixture(cx);
        for phase in [account::Status::Restoring, account::Status::SigningIn] {
            account::account(cx).unwrap().update(cx, |state, _| {
                state.snapshot.as_mut().unwrap().status = phase;
            });
            global(cx).update(cx, |connection, cx| {
                connection.automatic.set_enabled(true);
                connection.ensure_presence(false, cx);
                assert!(!connection.automatic.enabled());
                connection.ensure_presence(true, cx);
                assert!(!connection.automatic.enabled());
            });
        }
    });
}
