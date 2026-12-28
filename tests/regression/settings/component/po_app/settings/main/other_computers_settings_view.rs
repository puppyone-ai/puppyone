use super::*;
use crate::features::{
    computers::{LocalServerStatus, SharedFolder},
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::appearance::ActiveAppearance as _;
        div().size_full().child(self.0.update(cx, |s, cx| {
            let t = cx.palette();
            div()
                .size_full()
                .child(s.other_computers(t, cx))
                .child(s.render_access_dialog(window, cx))
        }))
    }
}
pub(super) struct Fixture {
    pub(super) cx: VisualTestContext,
    pub(super) text: Arc<RecordingText>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.cx.cx.quit();
    }
}
impl Fixture {
    pub(super) fn mount(signed_in: bool) -> Self {
        let text = Arc::new(RecordingText::default());
        let app =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text.clone());
        app.executor().allow_parking();
        crate::localization::set_current("en");
        let (broker, browser) = if signed_in {
            po_client::cloud_access::account::responding_account_fixture(Arc::new(|_| {
                Err(po_client::cloud_access::account::Error::Unavailable)
            }))
        } else {
            let (broker, browser, _control) = po_client::cloud_access::account::sign_in_fixture();
            (broker, browser)
        };
        app.update(|cx| {
            gpui_kit::init(cx);
            crate::features::flags::open_personal_computers_rollout(cx);
            crate::features::cloud::account::install_fixture(broker, browser, cx);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let settled = if signed_in {
            po_client::cloud_access::account::Status::Authenticated
        } else {
            po_client::cloud_access::account::Status::SignedOut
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
                        size: size(px(620.), px(740.)),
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
    pub(super) fn draw(&mut self) {
        self.cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
    fn reset_text(&mut self) {
        self.text.0.lock().unwrap().clear();
    }
    fn click(&mut self, id: &'static str) {
        let pos = self
            .cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        self.cx.simulate_click(pos, Modifiers::none());
        self.cx.run_until_parked();
        self.draw();
    }
    pub(super) fn said(&self, expected: &str) -> bool {
        self.text
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains(expected))
    }
    fn catalog(&mut self, devices: serde_json::Value, this: &str) {
        self.cx.update(|_, cx| {
            computers::global(cx).update(cx, |c, cx| {
                c.install_fixture(&serde_json::json!({ "devices": devices }), this, cx);
                cx.notify();
            })
        });
        self.draw();
    }
    fn sharing(&mut self, status: Option<LocalServerStatus>) {
        self.cx.update(|_, cx| {
            computers::local_server(cx).update(cx, |l, cx| {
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

const PEER_TILE: &str = "computer-dddddddd-dddd-4ddd-8ddd-dddddddddddd";

fn inbound_switch(enabled: bool) -> &'static str {
    let name = tr(
        if crate::platform::conventions::Conventions::current().os == crate::platform::os::Os::Macos
        {
            "settings.computers.useMac"
        } else {
            "settings.computers.useLocal"
        },
    );
    Box::leak(format!("switch:{name}:{}", if enabled { "on" } else { "off" }).into_boxed_str())
}

#[test]
fn the_shelf_and_panels_track_local_sharing_and_directory_changes() {
    let mut f = Fixture::mount(true);
    f.sharing(Some(LocalServerStatus {
        state: "off".into(),
        ..Default::default()
    }));
    assert!(f.said("Computers") && f.said("Only computers signed in to your account."));
    assert!(!f.said("Sharing from") && !f.said("Homepage"));
    assert!(f.cx.debug_bounds("sharing-pause").is_none());
    let notes = serde_json::json!([{"id":"aa000000-1111-4444-8888-000000000001",
        "name":"Notes", "state":"active", "revision":1, "capabilities":["folder.read"]}]);
    let me = device(THIS, "MacBook Pro", true, notes);
    f.catalog(
        serde_json::json!([
            me,
            device(OFFICE, "Office PC", false, serde_json::json!([]))
        ]),
        THIS,
    );
    let mut online = LocalServerStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        folders: vec![SharedFolder {
            folder_id: "aa000000-1111-4444-8888-000000000001".into(),
            name: "Notes".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    f.sharing(Some(online.clone()));
    let local = f.cx.debug_bounds("computer-this-computer").unwrap();
    let peer = f.cx.debug_bounds(PEER_TILE).unwrap();
    let add = f.cx.debug_bounds("computers-add").unwrap();
    assert!(local.right() < peer.left() && peer.right() < add.left());
    assert_eq!(peer.size, local.size);
    assert_eq!(local.size.height, px(116.));
    assert!(
        f.cx.debug_bounds("computer-0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f")
            .is_none()
    );
    assert!(f.cx.debug_bounds(inbound_switch(true)).is_some());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    f.click("access-folders");
    assert!(f.cx.debug_bounds("sharing-add-folder").is_some());
    assert!(f.said("View only") && f.said("Notes"));
    f.click("access-folders");
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    for said in ["MacBook Pro", "Office PC", "Offline"] {
        assert!(f.said(said), "{said}");
    }
    f.reset_text();
    f.click(PEER_TILE);
    for said in ["Last online 3 hours ago", "Show in the sidebar"] {
        assert!(f.said(said), "{said}");
    }
    assert!(f.cx.debug_bounds("access-folders").is_none());
    assert!(f.cx.debug_bounds(inbound_switch(true)).is_none());
    f.catalog(serde_json::json!([me]), THIS);
    assert!(f.cx.debug_bounds(PEER_TILE).is_none());
    assert!(f.cx.debug_bounds(inbound_switch(true)).is_some());
    online.paused = true;
    f.sharing(Some(online));
    assert!(f.cx.debug_bounds(inbound_switch(false)).is_some());
    assert!(f.cx.debug_bounds("access-folders").is_none());
    f.cx.update(|_, cx| computers::global(cx).update(cx, |c, _| c.reauth = true));
    f.draw();
    assert!(f.cx.debug_bounds("computer-access-account").is_some());
    assert!(f.cx.debug_bounds("sharing-pause").is_none());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    assert!(f.cx.debug_bounds("computer-this-computer").is_some());
}

/// Signed out it keeps its purpose and offers signing in.
#[test]
fn signed_out_it_keeps_its_purpose_and_offers_sign_in() {
    let mut f = Fixture::mount(false);
    assert!(f.said("Sign in to let your other computers access this one."));
    assert!(f.cx.debug_bounds("access-folders").is_none());
    assert!(!f.said("revoked"));
    assert!(f.said("Sign in"));
    assert!(f.cx.debug_bounds("computer-this-computer").is_some());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
}

#[test]
fn expired_cloud_login_does_not_hide_local_stop_controls_or_expose_paths() {
    let mut f = Fixture::mount(true);
    f.cx.update(|_, cx| computers::global(cx).update(cx, |c, _| c.reauth = true));
    // Deliver an active IPC snapshot after the remote credential expired.
    // It must still be possible to stop this share without disclosing its path.
    f.sharing(Some(LocalServerStatus {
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
    assert!(f.said("Pause") && f.cx.debug_bounds("access-folders").is_none());
    assert!(f.cx.debug_bounds("computer-access-account").is_some());
    assert!(f.cx.debug_bounds("sharing-add-folder").is_none());
    assert!(!f.said("Private path"));
    assert!(f.said("Your screen is being shared"));
    assert!(f.cx.debug_bounds("access-stop-screen").is_some());
}

#[test]
fn removed_computer_explains_recovery_without_granting_access() {
    let mut f = Fixture::mount(true);
    f.cx.update(|_, cx| computers::global(cx).update(cx, |c, _| c.reauth = true));
    f.sharing(Some(LocalServerStatus {
        state: "off".into(),
        screen_mode: Some("off".into()),
        ..Default::default()
    }));
    let local = f.cx.debug_bounds("computer-this-computer").unwrap();
    let sign_in = f.cx.debug_bounds("computer-access-account").unwrap();
    assert!(f.cx.debug_bounds("sharing-sign-in").is_none());
    assert!(sign_in.top() >= local.bottom());
    assert!(f.cx.debug_bounds("host-screen-mode").is_none());
    assert!(f.said("Screen") && f.said("Off"));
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
    f.click(PEER_TILE);
    assert!(f.said("Online") && f.said("CNM"));
    assert!(f.said("Show in the sidebar"));
    assert!(f.said("Work") && f.said("Notes") && !f.said("Old"));
    assert!(!f.said("Last online"));
    assert!(f.cx.debug_bounds("host-screen-mode").is_none());
    assert!(f.cx.debug_bounds("host-device-exec").is_none());
    assert!(f.cx.debug_bounds("access-folders").is_none());
    remote["state"] = "paused".into();
    f.text.0.lock().unwrap().clear();
    f.catalog(serde_json::json!([remote]), THIS);
    assert!(f.said("Paused"));
    assert!(!f.said("Can edit") && !f.said("Online"));
}

#[test]
fn home_scope_stays_with_its_folder_and_screen_modes_are_grouped() {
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
    f.sharing(Some(LocalServerStatus {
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
    assert!(f.cx.debug_bounds("host-screen-mode").is_some());
    assert!(f.cx.debug_bounds("host-screen-control").is_none());
    assert!(f.said("Work") && f.said("Home") && !f.said("Edit and run Agents"));
    f.click("access-folders");
    let work =
        f.cx.debug_bounds("shared-folder-aa000000-1111-4444-8888-000000000002")
            .unwrap();
    let home =
        f.cx.debug_bounds("shared-folder-aa000000-1111-4444-8888-000000000001")
            .unwrap();
    assert!(f.said("Edit and run Agents"));
    assert_eq!(home.size.height, px(38.));
    assert!(work.bottom() <= home.top());
    f.click("permissions-aa000000-1111-4444-8888-000000000001");
    for option in [
        "folder-aa000000-1111-4444-8888-000000000001-0",
        "folder-aa000000-1111-4444-8888-000000000001-1",
        "folder-aa000000-1111-4444-8888-000000000001-2",
    ] {
        assert!(f.cx.debug_bounds(option).is_some(), "{option}");
    }
}

#[test]
fn the_mention_and_control_buttons_explain_scope_before_granting() {
    let mut f = Fixture::mount(true);
    f.catalog(
        serde_json::json!([device(THIS, "Studio Mac", true, serde_json::json!([]))]),
        THIS,
    );
    let mut status = LocalServerStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        screen_mode: Some("off".into()),
        device_exec: Some(false),
        ..Default::default()
    };
    f.sharing(Some(status.clone()));
    f.click("computers-add");
    f.click("access-help");
    assert!(f.said("@Studio-Mac"));
    assert!(f.said("Open a shared folder") && f.said("The agent stays on your other computer"));
    assert!(f.cx.debug_bounds("access-confirm").is_none());
    f.click("access-cancel");
    f.click("host-device-exec");
    f.click("host-commands-on");
    assert!(f.said("How much disk space") && f.said("delete files"));
    assert!(f.cx.debug_bounds("access-confirm").is_some());
    f.click("access-cancel");
    assert!(f.cx.debug_bounds("host-device-exec").is_some());
    f.click("host-screen-mode");
    let off = f.cx.debug_bounds("host-screen-off").unwrap();
    let view = f.cx.debug_bounds("host-screen-view").unwrap();
    let control = f.cx.debug_bounds("host-screen-control").unwrap();
    assert!(off.bottom() <= view.top() && view.bottom() <= control.top());
    f.click("host-screen-control");
    assert!(f.said("move the pointer"));
    f.click("access-cancel");
    assert!(f.cx.debug_bounds("access-confirm").is_none());
    f.click("host-device-exec");
    f.click("host-commands-on");
    status.paused = true;
    f.sharing(Some(status));
    assert!(f.said("Your session changed"));
    f.click("access-cancel");
    assert!(f.cx.debug_bounds("host-screen-mode").is_none());
    assert!(f.cx.debug_bounds("access-confirm").is_none());
}

#[test]
fn the_switch_changes_local_auto_connect_and_never_fakes_a_successful_registration() {
    let mut f = Fixture::mount(true);
    f.cx.update(|_, cx| {
        crate::features::flags::open_personal_computers_rollout(cx);
        computers::local_server(cx).update(cx, |server, _| {
            server.use_dir(std::path::PathBuf::new());
        });
    });
    f.sharing(Some(LocalServerStatus {
        state: "off".into(),
        ..Default::default()
    }));
    let on = f.cx.debug_bounds(inbound_switch(true)).is_some();
    f.click(inbound_switch(on));
    assert!(f.cx.debug_bounds(inbound_switch(!on)).is_some());
    assert!(f.cx.debug_bounds("host-device-exec").is_none());
    assert!(!f.said("Online"));
    f.sharing(Some(LocalServerStatus {
        state: "online".into(),
        device_id: Some(THIS.into()),
        ..Default::default()
    }));
    assert!(f.cx.debug_bounds(inbound_switch(true)).is_some());
}

#[test]
fn deployment_failure_and_withdrawal_offer_retry_and_preserve_stop_only_controls() {
    use po_client::application::deployment::{Deployment, DeploymentStatus};
    let mut f = Fixture::mount(true);
    for (status, expected) in [
        (
            DeploymentStatus {
                snapshot: None,
                stale: true,
            },
            "Couldn’t check which computers",
        ),
        (
            DeploymentStatus {
                snapshot: Deployment::discover(
                    "https://qubits-api.puppyone.ai",
                    403,
                    &serde_json::Value::Null,
                ),
                stale: false,
            },
            "Personal computers are unavailable",
        ),
    ] {
        f.cx.update(|_, cx| crate::features::cloud::account::fixture_deployment(status, cx));
        f.sharing(Some(LocalServerStatus {
            state: "online".into(),
            device_id: Some(THIS.into()),
            screen_viewing: true,
            folders: vec![SharedFolder {
                name: "Private Path".into(),
                ..Default::default()
            }],
            ..Default::default()
        }));
        assert!(f.said(expected), "{expected}");
        assert!(f.cx.debug_bounds("retry-computer-discovery").is_some());
        assert!(f.cx.debug_bounds("access-stop-screen").is_some());
        assert!(f.cx.debug_bounds("sharing-pause").is_some());
        assert!(f.cx.debug_bounds("access-folders").is_none());
        assert!(!f.said("Private Path"));
    }
}
