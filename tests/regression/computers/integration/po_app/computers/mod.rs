use super::*;
use core::prelude::v1::test;
use gpui::TestAppContext;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

const THIS: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
const OFFICE: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

fn settle(cx: &mut TestAppContext, ready: impl Fn(&mut TestAppContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready(cx) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// `useHostDevices`: a read that failed says so rather than listing no
/// computers, and a retry reads again; what the account already answered
/// stays through a later failure; reads asked for while one is under way
/// are that one read. Only a current, confirmed peer can be removed.
#[gpui::test]
fn the_catalog_keeps_what_it_knew_and_removes_through_one_request(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::localization::set_current("en");
    let failing = Arc::new(Mutex::new(true));
    let retired = Arc::new(Mutex::new(false));
    let revoked = retired.clone();
    let reads = Arc::new(AtomicUsize::new(0));
    let (fail, read) = (failing.clone(), reads.clone());
    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        if request.path == "/hosts" {
            read.fetch_add(1, Ordering::SeqCst);
            if *revoked.lock().unwrap() {
                return Err(po_client::cloud_access::account::Error::Response(
                    403,
                    Some("session_revoked"),
                    Default::default(),
                ));
            }
            if *fail.lock().unwrap() {
                return Err(po_client::cloud_access::account::Error::Unavailable);
            }
            let device = |id: &str, name: &str| {
                serde_json::json!({"id": id, "name": name, "online": true, "state": "active",
                        "revision": 1, "folders": []})
            };
            return Ok(serde_json::json!({"devices": [device(THIS, "MacBook Pro"),
                    device(OFFICE, "Office PC")]}));
        }
        panic!(
            "an unsigned client must not send a destructive fallback: {}",
            request.path
        );
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle(cx, |cx| {
        cx.update(|cx| crate::features::cloud::account::has_account(cx))
    });
    let catalog = cx.update(global);
    let idle = |cx: &mut TestAppContext| {
        catalog.read_with(cx, |c, _| c.directory.loaded && !c.reading() && !c.pending)
    };
    catalog.update(cx, |c, cx| {
        c.ensure(true, true, true, cx);
        c.set_local(
            LocalMachine {
                device_id: Some(uuid::Uuid::new_v4()),
                current: Some(THIS.into()),
                ..Default::default()
            },
            cx,
        );
    });
    settle(cx, idle);
    catalog.read_with(cx, |c, _| assert!(c.error() && c.devices().is_empty()));
    *failing.lock().unwrap() = false;
    let before = reads.load(Ordering::SeqCst);
    // Asked again while the read is under way: still one read.
    catalog.update(cx, |c, cx| {
        c.ensure(true, true, true, cx);
        c.ensure(true, true, true, cx)
    });
    settle(cx, idle);
    assert_eq!(reads.load(Ordering::SeqCst), before + 1);
    catalog.read_with(cx, |c, _| {
        assert!(!c.error());
        let others: Vec<_> = c.others().map(|d| d.name.as_str()).collect();
        assert_eq!(others, ["Office PC"]);
    });
    // A later failure keeps what the account answered.
    *failing.lock().unwrap() = true;
    catalog.update(cx, |c, cx| c.ensure(true, true, true, cx));
    settle(cx, idle);
    catalog.read_with(cx, |c, _| assert!(c.error() && c.devices().len() == 2));
    *failing.lock().unwrap() = false;
    catalog.update(cx, |c, cx| {
        c.revoke_access(OFFICE.into(), cx);
        assert!(!c.pending, "do not remove from stale results");
        c.ensure(true, true, true, cx);
    });
    settle(cx, idle);
    let before = reads.load(Ordering::SeqCst);
    catalog.update(cx, |c, cx| {
        c.revoke_access(THIS.into(), cx);
        assert!(!c.pending);
        c.set_local(
            LocalMachine {
                previous: Some(OFFICE.to_uppercase()),
                ..c.registry().local().clone()
            },
            cx,
        );
        c.revoke_access(OFFICE.into(), cx);
        assert!(!c.pending);
        c.set_local(
            LocalMachine {
                previous: None,
                ..c.registry().local().clone()
            },
            cx,
        );
        c.revoke_access(OFFICE.into(), cx);
        assert!(c.pending);
    });
    // The fixture has no signing key. A failed proof keeps the row and
    // never retries with legacy DELETE.
    settle(cx, idle);
    catalog.read_with(cx, |c, _| {
        assert_eq!(c.action_error, Some("hosts.settings.revokeFailed"));
        assert!(c.other_device(OFFICE).is_some());
    });
    assert_eq!(reads.load(Ordering::SeqCst), before);
    // Simulate a valid caller against the isolated in-memory Host gateway.
    let temp = tempfile::tempdir().unwrap();
    let cloud = po_server_runtime::testing::fake(temp.path().to_owned());
    let real = catalog.update(cx, |c, cx| {
        let real = c.servers.replace(ServerConnections::new(cloud.clone()));
        c.revoke_access(OFFICE.into(), cx);
        c.revoke_access(OFFICE.into(), cx);
        real
    });
    settle(cx, idle);
    assert_eq!(*cloud.revoked.lock().unwrap(), [OFFICE.to_owned()]);
    catalog.update(cx, |c, _| {
        assert!(c.other_device(OFFICE).is_none() && c.action_error.is_none());
        c.servers = real;
    });
    *retired.lock().unwrap() = true;
    catalog.update(cx, |c, cx| c.ensure(true, true, true, cx));
    settle(cx, |cx| catalog.read_with(cx, |c, _| c.reauth));
    catalog.update(cx, |c, cx| {
        c.ensure(true, true, true, cx);
        assert!(c.registry().local().device_id.is_some());
        assert!(!c.reading() && !c.loaded() && c.devices().is_empty() && c.servers.is_none());
    });
}

#[gpui::test]
fn local_resolution_excludes_loopback_without_merging_names_or_paths(cx: &mut TestAppContext) {
    let catalog = cx.update(global);
    let previous = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let cloud = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let folder = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    let row = |id: &str| {
        serde_json::json!({
            "id":id, "name":"Steve", "platform":"darwin","state":"active","online":true,
            "folders":[{"id":folder,"name":"notes","state":"active","capabilities":["folder.read","folder.write","folder.agent"]}]
        })
    };
    let mut managed = row(cloud);
    managed["managed_by"] = "cloud".into();
    catalog.update(cx, |c, cx| {
        c.replace_for_test(
            po_client::application::computers::parse_catalog(
                &serde_json::json!({"devices":[row(THIS), row(previous), row(OFFICE), managed]}),
            )
            .unwrap(),
        );
        c.set_local(
            LocalMachine {
                resolving: true,
                ..Default::default()
            },
            cx,
        );
        assert!(!c.loaded());
        assert_eq!(c.others().count(), 0);
        c.set_local(
            LocalMachine {
                current: Some(THIS.to_ascii_uppercase()),
                device_id: Some(uuid::Uuid::new_v4()),
                previous: Some(previous.into()),
                resolving: false,
            },
            cx,
        );
        assert!(c.loaded());
        assert_eq!(c.this_registration().unwrap().id, THIS);
        assert_eq!(c.registry().local().previous.as_deref(), Some(previous));
        assert_eq!(
            c.others().map(|d| d.id.as_str()).collect::<Vec<_>>(),
            [OFFICE]
        );
        for id in [THIS, previous, cloud] {
            assert!(c.other_device(id).is_none());
            assert!(c.remote_agent_for(id, Some(folder)).is_none());
            assert!(c.remote_folder_for(id, Some(folder)).is_none());
        }
        assert!(c.remote_folder_for(OFFICE, Some(folder)).is_some());
        c.set_managed([OFFICE.to_uppercase()].into(), cx);
        assert!(c.other_device(OFFICE).is_none());
        assert!(c.remote_folder_for(OFFICE, Some(folder)).is_none());
        assert!(c.remote_agent_for(OFFICE, Some(folder)).is_none());
        assert!(c.remote_items(&HashSet::new()).is_empty());
        c.set_managed(Default::default(), cx);
        c.set_local(
            LocalMachine {
                resolving: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(
            c.others().count(),
            1,
            "reconnect keeps the last scoped identity"
        );
        // The same catalog on the other computer reverses the route.
        // Nothing on this client authorizes a rewrite of the old machine's paths.
        c.set_local(
            LocalMachine {
                current: Some(OFFICE.into()),
                ..Default::default()
            },
            cx,
        );
        assert_eq!(c.this_registration().unwrap().id, OFFICE);
        assert!(c.other_device(OFFICE).is_none());
        assert!(c.remote_folder_for(THIS, Some(folder)).is_some());
        assert!(c.remote_agent_for(THIS, Some(folder)).is_some());
        assert!(c.remote_agent_for(OFFICE, Some(folder)).is_none());
        assert!(c.registry().local().previous.is_none());
        let profile = c.registry().local().device_id.unwrap();
        c.reset();
        assert_eq!(c.this_device(), None);
        assert_eq!(c.registry().local().device_id, Some(profile));
    });
}

/// Regression for a controller with automatic inbound access disabled.
/// A directory read is the only Cloud operation, even if local IPC never starts.
#[gpui::test]
fn signed_in_controller_sees_windows_and_offline_computers_with_inbound_access_off(
    cx: &mut TestAppContext,
) {
    use crate::features::{flags, settings::PreferencesStore, cloud::account};
    cx.executor().allow_parking();
    let reads = Arc::new(AtomicUsize::new(0));
    let observed = reads.clone();
    let root = tempfile::tempdir().unwrap();
    let profile = crate::platform::paths::local_machine_id(root.path()).unwrap();
    let state = server_process::state_dir(root.path());
    assert!(!state.exists());
    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        assert_eq!(
            request.path, "/hosts",
            "passive discovery must not dial or enroll"
        );
        assert_eq!(request.method.as_str(), "GET");
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(serde_json::json!({"devices":[
            {"id":uuid::Uuid::new_v4(),"device_id":profile,"platform":"darwin","name":"This Mac","state":"active","online":true},
            {"id":OFFICE,"platform":"win32","name":"Windows","state":"active","online":true,"folders":[]},
            {"id":THIS,"platform":"linux","name":"Offline","state":"active","online":false,"folders":[]}
        ]}))
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    let prefs = cx.update(|cx| {
        flags::open_personal_computers_rollout(cx);
        account::install_fixture(broker, browser, cx);
        local_server(cx).update(cx, |link, _| link.use_dir(state.clone()));
        cx.new(|_| {
            let mut prefs = PreferencesStore::memory();
            prefs.state.automatic_computer_access = false;
            prefs.state.experimental.cloud_workspace = false;
            prefs
        })
    });
    settle(cx, |cx| cx.update(|cx| account::has_account(cx)));
    cx.update(|cx| discover(&prefs, false, cx));
    settle(cx, |cx| {
        cx.update(|cx| current(cx).is_some_and(|c| c.loaded() && !c.reading()))
    });
    cx.update(|cx| {
        let account_pool = account_connections(cx).unwrap();
        let directory = current(cx).unwrap();
        assert_eq!(
            directory
                .others()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>(),
            ["Windows", "Offline"]
        );
        assert_eq!(directory.registry().local().device_id, Some(profile));
        assert!(
            directory.this_device().is_none(),
            "the local profile is not a grant"
        );
        assert!(
            !state.exists(),
            "a passive read cannot initialize the Server"
        );
        assert!(directory.reachable(directory.other_device(OFFICE).unwrap(), cx));
        assert!(!directory.reachable(directory.other_device(THIS).unwrap(), cx));
        assert!(Arc::ptr_eq(&directory.servers().unwrap(), &account_pool));
        assert!(directory.remote_folder_for(OFFICE, None).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        flags::close_personal_computers_rollout(cx);
        discover(&prefs, false, cx);
        assert!(current(cx).is_none());
        assert!(read(cx).unwrap().devices().is_empty());
    });
}

#[gpui::test]
fn stable_windows_and_offline_rows_remain_while_this_mac_registers(cx: &mut TestAppContext) {
    let catalog = cx.update(global);
    let here = uuid::Uuid::new_v4();
    let windows = uuid::Uuid::new_v4();
    let offline = uuid::Uuid::new_v4();
    let legacy = uuid::Uuid::new_v4();
    let lab = uuid::Uuid::new_v4();
    catalog.update(cx, |c, cx| {
        c.set_local(LocalMachine { device_id: Some(here), resolving: true, ..Default::default() }, cx);
        c.replace_for_test(po_client::application::computers::parse_catalog(&serde_json::json!({"devices":[
            {"id":THIS, "device_id":here, "name":"Steve", "platform":"darwin", "state":"active", "online":true},
            {"id":OFFICE, "device_id":windows, "name":"Steve", "platform":"win32", "state":"active", "online":true},
            {"id":uuid::Uuid::new_v4(), "device_id":offline, "name":"Offline", "state":"active", "online":false},
            {"id":legacy, "name":"No stable identity yet", "state":"active","online":true},
            {"id":lab, "device_id":"vm:lab", "name":"Cloud", "state":"active", "online":true}
        ]})).unwrap());
        assert!(c.loaded());
        assert_eq!(c.others().map(|d|d.id.clone()).collect::<Vec<_>>(), [windows.to_string(),offline.to_string()]);
        assert_eq!(c.other_device(OFFICE).unwrap().id, windows.to_string());
        assert!(!c.registry().excludes_status(OFFICE));
        for hidden in [THIS,&here.to_string(),&legacy.to_string(),&lab.to_string()] {
            assert!(c.other_device(hidden).is_none());
            assert!(c.registry().excludes_status(hidden));
        }
        assert!(c.registry().excludes_status(&uuid::Uuid::new_v4().to_string()));
        assert!(c.remote_folder_for(OFFICE,None).is_none());
        c.set_local(LocalMachine { device_id: Some(here), current: Some(THIS.into()), ..Default::default() }, cx);
        assert!(c.other_device(&legacy.to_string()).is_some());
        assert!(c.other_device(THIS).is_none());
    });
}
