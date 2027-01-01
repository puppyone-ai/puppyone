use super::*;
use po_client::cloud_access::catalog::parse_projects;
use core::prelude::v1::test;
use po_client::cloud_access::account::Status;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// The Cloud's answers, path by path; a path with no answer fails. The
/// test scheduler runs requests on the test's own thread, so answers
/// are given before the work runs, never awaited.
#[derive(Default)]
struct Script {
    requests: Mutex<Vec<String>>,
    answers: Mutex<HashMap<String, Value>>,
    denied: std::sync::atomic::AtomicBool,
    org_denied: std::sync::atomic::AtomicBool,
}
impl Script {
    fn answer(&self, path: &str, value: Option<Value>) {
        let mut answers = self.answers.lock().unwrap();
        match value {
            Some(value) => answers.insert(path.into(), value),
            None => answers.remove(path),
        };
    }
    fn responder(self: &Arc<Self>) -> po_client::cloud_access::account::Responder {
        let script = self.clone();
        Arc::new(move |request| {
            script.requests.lock().unwrap().push(request.path.clone());
            if (request.path == LISTING && script.denied.load(std::sync::atomic::Ordering::Relaxed))
                || (request.path == "/organizations/"
                    && script.org_denied.load(std::sync::atomic::Ordering::Relaxed))
            {
                return Err(po_client::cloud_access::account::Error::Http(403));
            }
            script
                .answers
                .lock()
                .unwrap()
                .get(&request.path)
                .cloned()
                .ok_or(po_client::cloud_access::account::Error::Unavailable)
        })
    }
}
const LISTING: &str = "/projects/";
fn listing(ids: &[&str]) -> Value {
    json!({"code": 0, "data": ids.iter().map(|id| json!({
            "id": id, "name": format!("cloud-{id}"), "org_id": "org",
            "description": "private notes", "updated_at": "2026-05-01T00:00:00Z"
        })).collect::<Vec<_>>()})
}

struct Fixture {
    script: Arc<Script>,
    catalog: Entity<CloudCatalog>,
    broker: Arc<po_client::cloud_access::account::Broker>,
    dir: tempfile::TempDir,
}
fn fixture(cx: &mut TestAppContext) -> Fixture {
    cx.executor().allow_parking();
    let script = Arc::new(Script::default());
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(script.responder());
    let dir = tempfile::tempdir().unwrap();
    let catalog = cx.update(|cx| {
        crate::features::cloud::account::install_fixture(broker.clone(), browser, cx);
        global(cx)
    });
    settle(cx, crate::features::cloud::account::has_account);
    catalog.update(cx, |c, _| c.cache_dir = Some(dir.path().to_path_buf()));
    Fixture {
        script,
        catalog,
        broker,
        dir,
    }
}
#[track_caller]
fn settle(cx: &mut TestAppContext, mut done: impl FnMut(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !cx.update(|cx| done(cx)) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "the catalog did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
fn ids(f: &Fixture, cx: &mut TestAppContext) -> Option<Vec<String>> {
    f.catalog.read_with(cx, |c, _| match &c.state {
        State::Ready(entries) => Some(entries.iter().map(|e| e.id.clone()).collect()),
        _ => None,
    })
}
fn ensure(f: &Fixture, cx: &mut TestAppContext) {
    f.catalog.update(cx, |c, cx| c.ensure(true, false, cx));
}
fn set_status(status: Status, signed_in: bool, cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::features::cloud::account::account(cx)
            .unwrap()
            .update(cx, |a, cx| {
                let snapshot = a.snapshot.as_mut().unwrap();
                snapshot.status = status;
                if !signed_in {
                    snapshot.account = None;
                }
                cx.notify();
            })
    });
}

#[gpui::test]
fn a_single_listing_is_fresh_without_history_even_for_fifty_projects(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let names: Vec<_> = (0..50).map(|i| format!("project-{i}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    f.script.answer(LISTING, Some(listing(&names)));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    cx.run_until_parked();
    let requests = f.script.requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|p| p.as_str() == LISTING).count(), 1);
    assert!(!requests.iter().any(|p| p.ends_with("/commits")));
    assert_eq!(ids(&f, cx).unwrap().len(), 50);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    let stored: Value = serde_json::from_slice(
        &std::fs::read(f.dir.path().join("cloud-project-catalog.v1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["scope"], scope.as_str());
    assert_eq!(stored["projects"][0]["org_id"], "org");
    assert!(!stored.to_string().contains("private notes"));
}

/// Only show cached rows for the current account while revalidating online.
#[gpui::test]
fn a_kept_list_stands_in_only_for_its_own_account_online(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    let entries = parse_projects(&listing(&["old", "new"]));
    cache::write_catalog(f.dir.path(), &scope, &entries);
    f.script.answer(LISTING, Some(listing(&["old", "new"])));
    ensure(&f, cx);
    assert_eq!(ids(&f, cx), Some(vec!["old".into(), "new".into()]));
    f.catalog.read_with(cx, |c, _| {
        assert!(!c.fresh);
    });
    settle(cx, |cx| f.catalog.read(cx).fresh);
    // Another account's list, or one that cannot be read, never shows.
    let bob =
        serde_json::json!([serde_json::from_str::<Value>(&scope).unwrap()[0], "bob"]).to_string();
    for (scope, bytes) in [(Some(bob.as_str()), None), (None, Some(&b"{"[..]))] {
        f.catalog.update(cx, |c, _| c.forget());
        match (scope, bytes) {
            (Some(scope), _) => cache::write_catalog(f.dir.path(), scope, &entries),
            (_, Some(bytes)) => {
                std::fs::write(f.dir.path().join("cloud-project-catalog.v1.json"), bytes).unwrap()
            }
            _ => unreachable!(),
        }
        f.script.answer(LISTING, Some(listing(&[])));
        ensure(&f, cx);
        f.catalog
            .read_with(cx, |c, _| assert_eq!(c.state, State::Loading));
        settle(cx, |cx| f.catalog.read(cx).fresh);
    }
    // Offline: nothing kept shows, and the failed listing settles.
    cache::write_catalog(f.dir.path(), &scope, &entries);
    f.catalog.update(cx, |c, _| c.forget());
    set_status(Status::Offline, true, cx);
    f.script.answer(LISTING, None);
    ensure(&f, cx);
    f.catalog
        .read_with(cx, |c, _| assert_eq!(c.state, State::Loading));
    settle(cx, |cx| f.catalog.read(cx).fresh);
    f.catalog
        .read_with(cx, |c, _| assert_eq!(c.state, State::Failed));
}

#[gpui::test]
fn cloud_catalog_keeps_both_computers_and_retries_a_transient_failure(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    let entries = parse_projects(&listing(&["one", "two"]));
    cache::write_catalog(f.dir.path(), &scope, &entries);
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    assert_eq!(ids(&f, cx), Some(vec!["one".into(), "two".into()]));
    f.catalog.read_with(cx, |c, _| assert!(!c.fresh));
    assert_eq!(cache::catalog(f.dir.path(), &scope).unwrap(), entries);

    f.script.answer(LISTING, Some(listing(&["two", "three"])));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    settle(cx, |cx| f.catalog.read(cx).fresh);
    assert_eq!(ids(&f, cx), Some(vec!["two".into(), "three".into()]));
    f.catalog.read_with(cx, |c, _| assert!(!c.refresh_failed));
}

#[gpui::test]
fn malformed_listing_keeps_rows_but_a_real_empty_list_removes_them(cx: &mut TestAppContext) {
    let f = fixture(cx);
    f.script.answer(LISTING, Some(listing(&["one", "two"])));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    f.script
        .answer(LISTING, Some(json!({"code": 0, "data": null})));
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    assert_eq!(ids(&f, cx), Some(vec!["one".into(), "two".into()]));

    f.script.answer(LISTING, Some(listing(&[])));
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    settle(cx, |cx| f.catalog.read(cx).fresh);
    f.script.answer(LISTING, Some(listing(&["late"])));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(ids(&f, cx), Some(vec![]));
    assert_eq!(ListingFailure::from(po_client::cloud_access::account::Error::Http(403)),
        ListingFailure::Denied);
}

#[gpui::test]
fn revoked_projects_leave_the_display_cache_and_a_later_outage_cannot_restore_them(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering;
    let f = fixture(cx);
    f.script.answer(LISTING, Some(listing(&["private"])));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    assert!(f.dir.path().join("cloud-project-catalog.v1.json").is_file());
    f.script.denied.store(true, Ordering::Relaxed);
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    f.catalog.read_with(cx, |c, _| assert!(c.projects().is_empty()));
    assert!(!f.dir.path().join("cloud-project-catalog.v1.json").exists());
    f.script.denied.store(false, Ordering::Relaxed);
    f.script.answer(LISTING, None);
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    f.catalog.read_with(cx, |c, _| assert!(c.projects().is_empty()));
    f.script.answer(LISTING, Some(listing(&["current"])));
    cx.executor().advance_clock(std::time::Duration::from_secs(3));
    settle(cx, |cx| f.catalog.read(cx).projects().first().is_some_and(|entry| entry.id == "current"));
}

#[gpui::test]
fn disabling_cloud_cancels_an_outstanding_catalog_retry(cx: &mut TestAppContext) {
    let f = fixture(cx);
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    f.catalog.update(cx, |c, cx| c.ensure(false, false, cx));
    f.script.answer(LISTING, Some(listing(&["late"])));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    f.catalog
        .read_with(cx, |c, _| assert_eq!(c.state, State::Idle));
}

#[gpui::test]
fn cached_rows_are_replaced_after_a_new_session(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    cache::write_catalog(
        f.dir.path(),
        &scope,
        &parse_projects(&listing(&["old", "new"])),
    );
    f.script.answer(LISTING, Some(listing(&["old", "new"])));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    // A new sign-in of the same account keeps the list while it lists.
    let epoch =
        |cx: &App| crate::features::cloud::account::broker_and_binding(cx).map(|(_, b)| b.epoch);
    let before = cx.update(|cx| epoch(cx));
    po_client::cloud_access::account::sign_in_again(&f.broker, "alice");
    settle(cx, |cx| epoch(cx).is_some_and(|now| Some(now) != before));
    f.script.answer(LISTING, Some(listing(&["new"])));
    ensure(&f, cx);
    assert_eq!(ids(&f, cx), Some(vec!["old".into(), "new".into()]));
    settle(cx, |cx| f.catalog.read(cx).fresh);
    assert_eq!(ids(&f, cx), Some(vec!["new".into()]));
    let kept = cache::catalog(f.dir.path(), &scope).unwrap();
    assert_eq!(
        kept.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["new"]
    );
}

/// `forgets the names when the account signs out, not while its session
/// restores`, `drops that list if the session turns out to be gone`:
/// while a session restores the kept list stays on disk; signing out
/// removes it and the Cloud rows.
#[gpui::test]
fn signing_out_forgets_the_list_and_restoring_does_not(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    cache::write_catalog(f.dir.path(), &scope, &parse_projects(&listing(&["old"])));
    let kept = || f.dir.path().join("cloud-project-catalog.v1.json").exists();
    set_status(Status::Restoring, false, cx);
    ensure(&f, cx);
    assert!(kept());
    set_status(Status::SignedOut, false, cx);
    ensure(&f, cx);
    assert!(!kept());
    f.catalog
        .read_with(cx, |c, _| assert_eq!(c.state, State::Idle));
}

#[test]
fn the_project_envelope_parses_into_catalog_entries() {
    let value = serde_json::json!({"code":0,"data":[
        {"id":"p1","name":"Docs","updated_at":"2026-10-01T10:00:00Z"},
        {"id":"p2","name":"NoTime"},
        {"name":"missing id"}
    ]});
    let entries = parse_projects(&value);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].id, "p1");
    assert!(entries[0].updated.is_some());
    assert_eq!(entries[1].updated, None);
    assert!(parse_projects(&serde_json::json!({"code":0})).is_empty());
}

/// Simulate an actual in-flight browser round trip. sign_in_again() alone
/// skips SigningIn, which hid an early request consuming the pending epoch.
#[gpui::test]
fn verifying_access_keeps_projects_and_recovers_mac_windows_and_cloud(cx: &mut TestAppContext) {
    use crate::features::{cloud::account, computers};
    use po_client::application::computers::MachineRoute;
    use po_client::cloud_access::account as auth;
    cx.executor().allow_parking();
    let (broker, browser, control) = auth::sign_in_fixture();
    let script = Arc::new(Script::default());
    script.answer(LISTING, Some(listing(&["cloud-a"])));
    control.respond_with(script.responder());
    auth::relogin(&broker, "alice");
    let catalog = cx.update(|cx| {
        account::install_fixture(broker.clone(), browser, cx);
        global(cx)
    });
    settle(cx, |cx| account::status(cx) == Some(Status::Authenticated));
    catalog.update(cx, |c, cx| c.ensure(true, false, cx));
    settle(cx, |cx| catalog.read(cx).fresh);
    let initial = catalog.read_with(cx, |c, _| c.loaded_for.clone()).unwrap();
    assert!(!cx.update(|cx| account::sign_in_or_reopen(cx)));
    assert_eq!(control.starts(), 0);
    assert!(cx.update(|cx| account::verify_access(cx)));
    settle(cx, account::signing_in);
    let pending = cx.update(|cx| account::snapshot(cx).unwrap().epoch);
    assert!(cx.update(|cx| account::sign_in_or_reopen(cx)));
    assert!(cx.update(|cx| account::sign_up(cx)));
    assert_eq!(broker.subscribe().borrow().epoch, pending);
    assert_ne!(pending, initial.epoch);
    catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    cx.run_until_parked();
    catalog.read_with(cx, |c, _| {
        assert_eq!(c.loaded_for.as_ref(), Some(&initial));
        assert_eq!(c.projects()[0].id, "cloud-a");
    });
    script.answer(LISTING, Some(listing(&["cloud-a", "cloud-b"])));
    // Complete on the *same* generation as SigningIn, like the OAuth callback.
    auth::relogin(&broker, "alice");
    settle(cx, |cx| account::status(cx) == Some(Status::Authenticated));
    assert_eq!(
        cx.update(|cx| account::snapshot(cx).unwrap().epoch),
        pending
    );
    catalog.update(cx, |c, cx| c.ensure(true, false, cx));
    settle(cx, |cx| catalog.read(cx).fresh);
    let mac = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let win = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    cx.update(|cx| {
        let data = json!({"devices":[
            {"id":mac,"platform":"darwin","name":"STEVE","online":true,"state":"active","folders":[]},
            {"id":win,"platform":"win32","name":"CNM","online":true,"state":"active","folders":[]},
            {"id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","platform":"linux","managed_by":"cloud",
                "name":"VM","online":true,"state":"active","folders":[]}
        ]});
        computers::global(cx).update(cx, |h,cx| h.install_fixture(&data,mac,cx));
        let projects = catalog.read(cx).projects();
        let registry = computers::current(cx).unwrap().registry();
        let routes = registry.routes(projects).collect::<Vec<_>>();
        assert!(matches!(&routes[..], [MachineRoute::LocalIpc(_), MachineRoute::VmGateway(a),
            MachineRoute::VmGateway(b), MachineRoute::Relay(d)] if a.id=="cloud-a" && b.id=="cloud-b" && d.id==win));
    });
    // A different user must never inherit the previous names.
    auth::sign_in_again(&broker, "bob");
    settle(cx, |cx| {
        account::broker_and_binding(cx).is_some_and(|(_, b)| b.user == "bob")
    });
    catalog.update(cx, |c, cx| c.ensure(true, false, cx));
    assert!(catalog.read_with(cx, |c, _| c.projects().is_empty()));
    assert!(cx.update(|cx| computers::current(cx).is_none()));
    broker.shutdown();
}

#[gpui::test]
fn revalidating_a_saved_session_keeps_the_directory_without_starting_a_request(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::account;
    let f = fixture(cx);
    f.script.answer(LISTING, Some(listing(&["first"])));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    set_status(Status::Restoring, true, cx);
    f.script.answer(LISTING, Some(listing(&["other"])));
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    cx.run_until_parked();
    assert!(!cx.update(|cx| account::has_account(cx)));
    assert_eq!(ids(&f, cx).unwrap(), ["first"]);
    set_status(Status::Authenticated, true, cx);
    assert!(cx.update(|cx| account::has_account(cx)));
    ensure(&f, cx);
    assert_eq!(ids(&f, cx).unwrap(), ["first"]);
}

#[gpui::test]
fn deployment_withdrawal_clears_disk_and_ignores_late_refresh_intent(cx: &mut TestAppContext) {
    use po_client::application::deployment::{Deployment, DeploymentStatus};
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    let change = |code, cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::features::cloud::account::fixture_deployment(
                DeploymentStatus {
                    snapshot: Deployment::discover("https://api.puppyone.ai", code, &json!({
                        "schemaVersion": 1,
                        "capabilities": po_client::application::deployment::DeploymentCapabilities::LEGACY
                    })),
                    stale:false
                }, cx);
        });
    };
    f.script.answer(LISTING, Some(listing(&["prior"])));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    assert!(cache::catalog(f.dir.path(), &scope).is_some());
    change(403, cx);
    f.catalog.update(cx, |c, cx| c.ensure(false, false, cx));
    assert!(cache::catalog(f.dir.path(), &scope).is_none());
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    cx.run_until_parked();
    assert_eq!(ids(&f, cx), None);
    f.script.answer(LISTING, None);
    change(200, cx);
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    assert_eq!(ids(&f, cx), None);
}

fn memberships(team: bool) -> Value {
    let mut list = vec![
        json!({"id":"home","name":"Home","is_default":true,"role":"owner","can_create_projects":true}),
    ];
    if team {
        list.push(json!({"id":"org","name":"Group","is_default":false,"role":"member","can_create_projects":false}));
    }
    json!(list)
}

#[gpui::test]
fn organization_switch_revalidates_the_same_login_and_keeps_only_target_rows_visible(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud;

    let f = fixture(cx);
    let orgs = cx.update(cloud::global_machines);
    f.script.answer("/organizations/", Some(memberships(true)));
    orgs.update(cx, |o, cx| o.ensure(true, true, true, cx));
    settle(cx, |cx| orgs.read(cx).organizations().len() == 2);
    let key = orgs.read_with(cx, |o, _| o.authority().unwrap().to_owned());
    let mut old = listing(&["lisa"]);
    old["data"][0]["org_id"] = json!("home");
    f.script.answer(LISTING, Some(old.clone()));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    let visible = |cx: &App| f.catalog.read(cx).visible_projects(cx)
        .into_iter().map(|e| e.id).collect::<Vec<_>>();
    let mut updated = listing(&["test"]);
    updated["data"].as_array_mut().unwrap().push(old["data"][0].clone());
    f.script.answer(LISTING, Some(updated));
    cx.update(|cx| {
        assert_eq!(visible(cx), ["lisa"]);
        let epoch = f.catalog.read(cx).epoch;
        assert!(!cloud::switch_organization(&key, "unknown", cx));
        assert!(cloud::switch_organization(&key, "home", cx));
        assert_eq!(f.catalog.read(cx).epoch, epoch);
        assert!(cloud::switch_organization(&key, "org", cx));
        assert!(visible(cx).is_empty());
        assert!(f.catalog.read(cx).epoch > epoch);
    });
    settle(cx, |cx| f.catalog.read(cx).fresh);
    cx.update(|cx| {
        assert_eq!(visible(cx), ["test"]);
        assert_eq!(f.catalog.read(cx).projects().len(), 2);
        assert!(cloud::switch_organization(&key, "home", cx));
        assert_eq!(visible(cx), ["lisa"]);
    });
}

#[gpui::test]
fn membership_change_retires_only_the_missing_organization_even_during_an_outage(
    cx: &mut TestAppContext,
) {
    let f = fixture(cx);
    let organizations = cx.update(crate::features::cloud::global_machines);
    let refresh = |team: bool, cx: &mut TestAppContext| {
        f.script.answer("/organizations/", Some(memberships(team)));
        organizations.update(cx, |o, cx| o.ensure(true, true, true, cx));
        settle(cx, |cx| {
            organizations.read(cx).organizations().len() == if team { 2 } else { 1 }
        });
    };
    refresh(true, cx);
    let mut answer = listing(&["prior", "safe"]);
    answer["data"][1]["org_id"] = json!("home");
    f.script.answer(LISTING, Some(answer));
    ensure(&f, cx);
    settle(cx, |cx| f.catalog.read(cx).fresh);
    assert_eq!(f.catalog.read_with(cx, |c, _| c.projects().len()), 2);
    f.script.answer(LISTING, None);
    refresh(false, cx);
    assert_eq!(ids(&f, cx), Some(vec!["safe".into()]));
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    assert_eq!(cache::catalog(f.dir.path(), &scope).unwrap().len(), 1);
    refresh(true, cx);
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    settle(cx, |cx| f.catalog.read(cx).refresh_failed);
    assert_eq!(ids(&f, cx), Some(vec!["safe".into()]));
}

#[gpui::test]
fn organization_failure_recovers_without_another_ui_action(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let orgs = cx.update(crate::features::cloud::global_machines);
    orgs.update(cx, |o, cx| o.ensure(true, true, false, cx));
    settle(cx, |cx| {
        orgs.read(cx).status() == crate::features::cloud::MachinesStatus::Error
    });
    f.script.answer("/organizations/", Some(memberships(true)));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    cx.run_until_parked();
    assert_eq!(orgs.read_with(cx, |o, _| o.organizations().len()), 2);
}

#[gpui::test]
fn an_organization_refusal_before_first_render_also_revokes_disk_rows(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering;
    let f = fixture(cx);
    let scope = cx.update(|cx| CloudCatalog::scope(cx)).unwrap();
    cache::write_catalog(f.dir.path(), &scope, &parse_projects(&listing(&["old"])));
    let orgs = cx.update(crate::features::cloud::global_machines);
    let refresh = |cx: &mut TestAppContext| {
        orgs.update(cx, |o, cx| o.ensure(true, true, true, cx));
        cx.run_until_parked();
    };
    // The organization request can finish while the project list is still idle.
    f.script.org_denied.store(true, Ordering::Relaxed);
    refresh(cx);
    assert!(cache::catalog(f.dir.path(), &scope).is_none());
    f.script.answer(LISTING, Some(listing(&["old"])));
    ensure(&f, cx);
    cx.run_until_parked();
    assert_eq!(ids(&f, cx), None);
    // Rejoining an organization cannot restore a revoked row during an outage.
    f.script.org_denied.store(false, Ordering::Relaxed);
    f.script.answer("/organizations/", Some(memberships(true)));
    f.script.answer(LISTING, None);
    refresh(cx);
    assert!(f.catalog.read_with(cx, |c, _| c.refresh_failed));
    assert_eq!(ids(&f, cx), None);
    f.script.answer(LISTING, Some(listing(&["new"])));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    cx.run_until_parked();
    assert_eq!(ids(&f, cx).unwrap(), ["new"]);
    // A later refusal must also win against a successful project response.
    f.script.org_denied.store(true, Ordering::Relaxed);
    f.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
    refresh(cx);
    assert_eq!(ids(&f, cx), None);
    assert!(cache::catalog(f.dir.path(), &scope).is_none());
}

#[gpui::test]
fn transient_membership_failure_keeps_the_label_but_forbids_new_computers(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let orgs = cx.update(crate::features::cloud::global_machines);
    for available in [true, false, true] {
        f.script
            .answer("/organizations/", available.then(|| memberships(false)));
        orgs.update(cx, |o, cx| o.ensure(true, true, true, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                crate::features::cloud::active_organization(cx).unwrap().id,
                "home"
            );
            assert_eq!(
                crate::features::cloud::creation_organization(cx).is_some(),
                available
            );
        });
    }
}
