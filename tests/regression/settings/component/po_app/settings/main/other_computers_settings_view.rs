use super::*;
use crate::features::{
    hosts::{HostStatus, SharedFolder},
    settings::PreferencesStore,
};
use crate::test_support::RecordingText;
use core::prelude::v1::test;
use gpui::{TestAppContext, TestDispatcher, VisualTestContext};
use std::{sync::Arc, time::Duration};

const THIS: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
const OFFICE: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

struct Page(Entity<SettingsWorkspaceSurface>);
impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::appearance::ActiveAppearance as _;
        div().size_full().child(self.0.update(cx, |s, cx| {
            let t = cx.palette();
            s.other_computers(t, cx)
        }))
    }
}
struct Fixture {
    cx: VisualTestContext,
    text: Arc<RecordingText>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.cx.cx.quit();
    }
}
impl Fixture {
    fn mount(signed_in: bool) -> Self {
        let text = Arc::new(RecordingText::default());
        let app =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text.clone());
        app.executor().allow_parking();
        crate::localization::set_current("en");
        let (broker, browser) = if signed_in {
            crate::cloud::auth::responding_account_fixture(Arc::new(|_| {
                Err(crate::cloud::auth::Error::Unavailable)
            }))
        } else {
            let (broker, browser, _control) = crate::cloud::auth::sign_in_fixture();
            (broker, browser)
        };
        app.update(|cx| {
            gpui_kit::init(cx);
            crate::features::cloud::account::install_fixture(broker, browser, cx);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let settled = if signed_in {
            crate::cloud::auth::Status::Authenticated
        } else {
            crate::cloud::auth::Status::SignedOut
        };
        while app.update(|cx| crate::features::cloud::account::status(cx)) != Some(settled) {
            app.run_until_parked();
            assert!(std::time::Instant::now() < deadline);
        }
        let window = app.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(900.), px(1200.)),
                    })),
                    ..Default::default()
                },
                |w, cx| {
                    let prefs = cx.new(|_| PreferencesStore::memory());
                    let surface = cx.new(|cx| SettingsWorkspaceSurface::new(prefs, w, cx));
                    let view = cx.new(|_| Page(surface));
                    cx.new(|cx| gpui_kit::base::Root::new(view, w, cx))
                },
            )
            .unwrap()
        });
        let mut fixture = Self {
            cx: VisualTestContext::from_window(window.into(), &app),
            text,
        };
        fixture.draw();
        fixture
    }
    fn draw(&mut self) {
        self.cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
    fn said(&self, expected: &str) -> bool {
        self.text
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains(expected))
    }
    fn catalog(&mut self, devices: serde_json::Value, this: &str) {
        self.cx.update(|_, cx| {
            hosts::global(cx).update(cx, |c, cx| {
                c.install_fixture(&serde_json::json!({ "devices": devices }), this, cx);
                cx.notify();
            })
        });
        self.draw();
    }
    fn sharing(&mut self, status: Option<HostStatus>) {
        self.cx.update(|_, cx| {
            hosts::host_link(cx).update(cx, |l, cx| {
                l.status = status;
                cx.notify();
            })
        });
        self.draw();
    }
}
fn device(id: &str, name: &str, online: bool, folders: serde_json::Value) -> serde_json::Value {
    let seen = (chrono::Utc::now() - chrono::Duration::hours(3)).to_rfc3339();
    serde_json::json!({"id": id, "name": name, "online": online, "last_seen_at": seen,
            "state": "active", "revision": 1, "folders": folders})
}

/// The two sections keep separate actions, permissions and device status.
#[test]
fn this_computer_and_the_others_read_as_the_host_and_the_catalog_say() {
    let mut f = Fixture::mount(true);
    // Nothing read yet of the computers: this computer still shows.
    f.sharing(Some(HostStatus {
        state: "off".into(),
        ..Default::default()
    }));
    assert!(f.said("Computer access") && f.said("This computer"));
    assert!(f.said("Access off") && f.said("Folders and agents"));
    assert!(f.said("No folders available"));
    assert!(!f.said("Sharing from") && !f.said("Homepage"));
    assert!(f.said("Loading"));
    assert!(f.cx.debug_bounds("sharing-pause").is_none());
    assert!(!f.said("Allow access at login"));
    // Only this computer: no others yet.
    f.catalog(
        serde_json::json!([device(THIS, "MacBook Pro", true, serde_json::json!([]))]),
        THIS,
    );
    assert!(f.said("No other computers."));
    // Sharing one folder, view only, with another computer offline.
    let notes = serde_json::json!([{"id": "notes", "name": "Notes", "state": "active",
            "revision": 1, "capabilities": ["folder.read"]}]);
    f.catalog(
        serde_json::json!([
            device(THIS, "MacBook Pro", true, notes),
            device(OFFICE, "Office PC", false, serde_json::json!([]))
        ]),
        THIS,
    );
    f.sharing(Some(HostStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        folders: vec![SharedFolder {
            folder_id: "notes".into(),
            name: "Notes".into(),
            ..Default::default()
        }],
        ..Default::default()
    }));
    for said in [
        "MacBook Pro",
        "Online",
        "Notes",
        "View only",
        "Pause",
        "Office PC",
        "Offline",
        "Last online 3 hours ago",
    ] {
        assert!(f.said(said), "{said}");
    }
    assert!(f.cx.debug_bounds("sharing-pause").is_some());
    assert!(f.cx.debug_bounds("computer-this-computer").is_some());
    assert!(
        f.cx.debug_bounds("computer-dddddddd-dddd-4ddd-8ddd-dddddddddddd")
            .is_some()
    );
    assert!(
        f.cx.debug_bounds("computer-0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f")
            .is_none()
    );
    // Paused: Resume where Pause was.
    f.sharing(Some(HostStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        paused: true,
        folders: vec![SharedFolder {
            folder_id: "notes".into(),
            name: "Notes".into(),
            ..Default::default()
        }],
        ..Default::default()
    }));
    assert!(f.said("Paused") && f.said("Resume"));
    f.cx.update(|_, cx| hosts::global(cx).update(cx, |c, _| c.reauth = true));
    f.draw();
    assert!(f.cx.debug_bounds("computer-access-account").is_some());
    assert!(f.cx.debug_bounds("sharing-pause").is_none());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    assert!(f.cx.debug_bounds("computer-this-computer").is_some());
    assert!(
        f.cx.debug_bounds("computer-dddddddd-dddd-4ddd-8ddd-dddddddddddd")
            .is_none()
    );
}

/// Signed out it keeps its purpose and offers signing in.
#[test]
fn signed_out_it_keeps_its_purpose_and_offers_sign_in() {
    let mut f = Fixture::mount(false);
    assert!(f.said("Sign in to let your other computers access this one."));
    assert!(f.said("Sign in to see your other computers and their status."));
    assert!(!f.said("revoked"));
    assert!(f.said("Sign in"));
    assert!(f.cx.debug_bounds("computer-this-computer").is_some());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
}

#[test]
fn expired_cloud_login_does_not_hide_local_stop_controls_or_expose_paths() {
    let mut f = Fixture::mount(true);
    f.cx.update(|_, cx| hosts::global(cx).update(cx, |c, _| c.reauth = true));
    // Deliver an active IPC snapshot after the remote credential expired.
    // It must still be possible to stop this share without disclosing its path.
    f.sharing(Some(HostStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        screen_mode: Some("view".into()),
        screen_viewing: true,
        folders: vec![SharedFolder {
            name: "Private path".into(),
            ..Default::default()
        }],
        ..Default::default()
    }));
    assert!(f.cx.debug_bounds("sharing-pause").is_some());
    assert!(f.said("Pause") && f.said("Other computers"));
    assert!(f.cx.debug_bounds("computer-access-account").is_some());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    assert!(!f.said("Private path"));
    assert!(f.said("Your screen is being shared"));
    assert!(
        f.cx.debug_bounds("switch:Allow screen viewing:on")
            .is_some()
    );
}

#[test]
fn removed_computer_explains_recovery_and_keeps_both_permissions_visible() {
    let mut f = Fixture::mount(true);
    f.cx.update(|_, cx| hosts::global(cx).update(cx, |c, _| c.reauth = true));
    f.sharing(Some(HostStatus {
        state: "off".into(),
        screen_mode: Some("off".into()),
        ..Default::default()
    }));
    let local = f.cx.debug_bounds("computer-this-computer").unwrap();
    let sign_in = f.cx.debug_bounds("computer-access-account").unwrap();
    assert!(f.cx.debug_bounds("sharing-sign-in").is_none());
    let view =
        f.cx.debug_bounds("switch:Allow screen viewing:off")
            .unwrap();
    let control =
        f.cx.debug_bounds("switch:Allow keyboard and mouse control:off")
            .unwrap();
    assert!(local.contains(&sign_in.center()));
    assert!(view.origin.y > local.origin.y && control.origin.y > view.origin.y);
    assert!(f.said("Access to this computer was revoked"));
    assert!(f.said("Verify your account"));
    assert!(!f.said("Sign in with browser"));
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    assert!(f.cx.debug_bounds("sharing-reconnect").is_none());
}

#[test]
fn remote_status_and_permissions_describe_the_machine_without_opening_it() {
    let mut f = Fixture::mount(true);
    let folders = serde_json::json!([
        {"id":"aa000000-1111-4444-8888-000000000001","name":"Work","state":"active","capabilities":["folder.read","folder.write","folder.agent"]},
        {"id":"aa000000-1111-4444-8888-000000000002","name":"Notes","state":"active","capabilities":["folder.read"]},
        {"id":"aa000000-1111-4444-8888-000000000003","name":"Old","state":"paused","capabilities":["folder.read","folder.write","folder.shell"]}
    ]);
    let mut remote = device(OFFICE, "CNM", true, folders);
    remote["platform"] = "win32".into();
    f.catalog(serde_json::json!([remote]), THIS);
    assert!(f.said("Online") && f.said("CNM"));
    assert!(f.said("Hide from sidebar") && f.said("Manage devices"));
    assert!(!f.said("Revoke access"));
    assert!(f.said("Windows · 2 shared folders") && f.said("Can edit (1) · Agent (1)"));
    assert!(!f.said("Terminal") && !f.said("Notes") && !f.said("Last online"));
    remote["state"] = "paused".into();
    f.text.0.lock().unwrap().clear();
    f.catalog(serde_json::json!([remote]), THIS);
    assert!(f.said("Paused"));
    assert!(!f.said("Can edit") && !f.said("Online"));
}

#[test]
fn home_scope_stays_with_its_folder_and_switches_align_above_the_peer_list() {
    let mut f = Fixture::mount(true);
    let home_id = "aa000000-1111-4444-8888-000000000001";
    let work_id = "aa000000-1111-4444-8888-000000000002";
    let folders = serde_json::json!([
        {"id":work_id, "name":"Work", "state":"active", "capabilities":["folder.read"]},
        {"id":home_id, "name":"Home", "is_home":true, "state":"active",
         "capabilities":["folder.read","folder.write","folder.agent"]}
    ]);
    f.catalog(
        serde_json::json!([
            device(THIS, "STEVE", true, folders),
            device(OFFICE, "CNM", true, serde_json::json!([]))
        ]),
        THIS,
    );
    let mut home = SharedFolder {
        folder_id: home_id.into(),
        name: "Home".into(),
        writable: true,
        ..Default::default()
    };
    home.execution.agent = true;
    f.sharing(Some(HostStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        screen_mode: Some("off".into()),
        folders: vec![
            SharedFolder {
                folder_id: work_id.into(),
                name: "Work".into(),
                ..Default::default()
            },
            home,
        ],
        ..Default::default()
    }));
    let local = f.cx.debug_bounds("computer-this-computer").unwrap();
    let work =
        f.cx.debug_bounds("shared-folder-aa000000-1111-4444-8888-000000000002")
            .unwrap();
    let home =
        f.cx.debug_bounds("shared-folder-aa000000-1111-4444-8888-000000000001")
            .unwrap();
    let view =
        f.cx.debug_bounds("switch:Allow screen viewing:off")
            .unwrap();
    let control =
        f.cx.debug_bounds("switch:Allow keyboard and mouse control:off")
            .unwrap();
    let peer =
        f.cx.debug_bounds("computer-dddddddd-dddd-4ddd-8ddd-dddddddddddd")
            .unwrap();
    assert!(
        f.said("run agents as you") && f.said("Can edit · Agent"),
        "{:?}",
        f.text.0.lock().unwrap()
    );
    assert!(home.size.height > work.size.height);
    assert!(local.bottom() <= work.top() && work.bottom() <= home.top());
    assert!(
        home.bottom() <= view.top()
            && view.bottom() <= control.top()
            && control.bottom() < peer.top()
    );
    assert_eq!(view.center().x, control.center().x);
    assert_eq!(local.left(), peer.left());
    assert_eq!(local.right(), peer.right());
}
