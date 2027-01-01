//! End-to-end GPUI integration tests for Cloud Computer Screen
//! (`CloudComputerScreen`, `VncScreenViewer`, `CloudComputerSettings`).
use super::*;
use po_client::cloud_access::account::{
    Error as AuthError, Responder, ScreenResponder, ScreenSocket, responding_screen_account_fixture,
};
use crate::features::settings::Page;
use po_client::cloud_access::computers::sandbox::ScreenAvailability;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

fn click_selector(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing selector `{selector}`"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

/// Native ADE placements must keep the monitor and the complete toolbar
/// together, centered within their measured pane rather than the whole window.
fn assert_centered_ade_monitor(cx: &mut VisualTestContext) {
    let stage = cx.debug_bounds("cloud-screen-stage").unwrap();
    let bezel = cx.debug_bounds("cloud-screen-bezel").unwrap();
    let bar = cx.debug_bounds("cloud-screen-toolbar").unwrap();
    let above = f32::from(bezel.top() - stage.top());
    let below = f32::from(stage.bottom() - bar.bottom());
    assert!(
        above >= -1. && below >= -1. && (above - below).abs() <= 1.1,
        "center the whole monitor: {bezel:?} and {bar:?} in {stage:?}"
    );
    assert!(bar.top() >= bezel.bottom());
    for id in [
        "cloud-screen-toolbar-control",
        "cloud-screen-screenshot",
        "cloud-screen-expand",
        "cloud-screen-more-trigger",
        "cloud-screen-led",
        "cloud-screen-power",
    ] {
        let action = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            action.left() >= bar.left() && action.right() <= bar.right(),
            "{id}: {action:?} in {bar:?}"
        );
    }
}

/// The open screen sits inside its flush pure-black sidebar padding bezel at
/// the top of the stage, horizontally centred at the desktop's shape (the test
/// desktop is 4×2: 2:1), with room underneath for the restrained toolbar.
fn assert_screen_on_stage(cx: &mut VisualTestContext) {
    let stage = cx.debug_bounds("cloud-screen-stage").unwrap();
    let bezel = cx.debug_bounds("cloud-screen-bezel").unwrap();
    let live = cx.debug_bounds("cloud-screen-live").unwrap();
    let (w, h) = (f32::from(live.size.width), f32::from(live.size.height));
    assert!((w / h - 2.).abs() < 0.02, "{live:?}");
    // Pure-black bezel fills flush to the sidebar's left/top/right edges (0px outer gray gap).
    assert!(
        (f32::from(bezel.origin.x - stage.origin.x)).abs() <= 1.,
        "{bezel:?} in {stage:?}"
    );
    assert!(
        (f32::from(bezel.origin.y - stage.origin.y)).abs() <= 1.,
        "{bezel:?} in {stage:?}"
    );
    assert!(
        (f32::from(bezel.size.width - stage.size.width)).abs() <= 1.,
        "{bezel:?} in {stage:?}"
    );
    // Live screen sits cleanly inset by >= 12px pure-black padding on top/left/right/bottom.
    let left = f32::from(live.origin.x - bezel.origin.x);
    let right = f32::from(bezel.bottom_right().x - live.bottom_right().x);
    let top = f32::from(live.origin.y - bezel.origin.y);
    let bottom_pad = f32::from(bezel.bottom_right().y - live.bottom_right().y);
    let below_bezel = f32::from(stage.bottom_right().y - bezel.bottom_right().y);
    for pad in [left, right, top, bottom_pad] {
        assert!(pad >= 11.5, "{live:?} inside {bezel:?}");
    }
    assert!(
        (top - 12.).abs() <= 1.,
        "top black padding is 12px: {live:?} in {bezel:?}"
    );
    assert!(
        (bottom_pad - 12.).abs() <= 1.,
        "bottom black padding is 12px: {live:?} in {bezel:?}"
    );
    assert!(
        below_bezel >= 43.5,
        "room below bezel for toolbar: {bezel:?} in {stage:?}"
    );
    assert!(
        (left - right).abs() <= 1.,
        "horizontally centred: {live:?} in {bezel:?}"
    );
}

fn repository_context_json() -> Value {
    json!({
        "code": 0,
        "data": {
            "target": {"kind": "project_root", "project_id": "project-a"},
            "project": {
                "id": "project-a",
                "name": "Fixture Cloud",
                "capabilities": ["content.read", "content.write"],
            },
            "scope_path": null,
        }
    })
}

fn sandbox_json(desktop_on: bool, desktop_installed: bool, stream_on: bool) -> Value {
    let profile = if desktop_installed { "desktop" } else { "base" };
    let next_profile = if desktop_on { "desktop" } else { "base" };
    let (stream_enabled, stream_reason) = if !desktop_installed {
        (false, Value::String("requires".into()))
    } else if !stream_on {
        (false, Value::String("user_disabled".into()))
    } else {
        (true, Value::Null)
    };
    json!({
        "profile": profile,
        "next_profile": next_profile,
        "settings": {
            "desktop": desktop_on,
            "screen_stream": stream_on,
        },
        "features": [
            {
                "id": "desktop",
                "enabled": desktop_on && desktop_installed,
                "installed": desktop_installed,
                "preview": false,
                "requires": [],
            },
            {
                "id": "screen_stream",
                "enabled": stream_enabled,
                "installed": desktop_installed,
                "preview": false,
                "reason": stream_reason,
                "transport": "vnc",
                "requires": ["desktop"],
            }
        ]
    })
}

fn settle_screen(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: &dyn Fn(&Shell, &App) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.update(|_, cx| ready(view.read(cx), cx)) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not settle"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn block_on_rfb<F: std::future::Future>(fut: F) -> F::Output {
    struct ThreadWaker(std::thread::Thread);
    impl std::task::Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => return out,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

fn spawn_rfb_frame_server(server_sock: ScreenSocket, hold_open: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        block_on_rfb(async move {
            if server_sock.send(b"RFB 003.008\n".to_vec()).await.is_err() {
                return;
            }
            if server_sock.recv().await.is_none() {
                return;
            }
            if server_sock.send(vec![1, 1]).await.is_err() {
                return;
            }
            if server_sock.recv().await.is_none() {
                return;
            }
            if server_sock.send(0u32.to_be_bytes().to_vec()).await.is_err() {
                return;
            }
            if server_sock.recv().await.is_none() {
                return;
            }

            // ServerInit: 4x2 desktop named "po".
            let mut init = Vec::new();
            init.extend_from_slice(&4u16.to_be_bytes());
            init.extend_from_slice(&2u16.to_be_bytes());
            init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
            init.extend_from_slice(&2u32.to_be_bytes());
            init.extend_from_slice(b"po");
            if server_sock.send(init).await.is_err() {
                return;
            }
            if server_sock.recv().await.is_none() {
                return;
            }

            // Send one 4x2 Raw FramebufferUpdate (8 pixels * 4 bytes = 32 bytes).
            let mut update = vec![0, 0];
            update.extend_from_slice(&1u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&0u16.to_be_bytes());
            update.extend_from_slice(&4u16.to_be_bytes());
            update.extend_from_slice(&2u16.to_be_bytes());
            update.extend_from_slice(&0i32.to_be_bytes());
            for _ in 0..8 {
                update.extend_from_slice(&[0x33, 0x66, 0x99, 0xff]);
            }
            let _ = server_sock.send(update).await;

            while hold_open.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    });
}

fn open_cloud_project_window(
    cx: &mut TestAppContext,
    enable_screen_flag: bool,
    api: Responder,
    screen: ScreenResponder,
) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup(cx);
    let directory = cloud_project_responder();
    let api = with_catalog(Arc::new(move |request| {
        if request.path == "/organizations/" { directory(request) } else { api(request) }
    }));
    let (broker, browser) = responding_screen_account_fixture(api, screen);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, _| {
            p.state.experimental.cloud_workspace = true;
            p.state.experimental.cloud_computer_screen = enable_screen_flag;
        });
        let screen = s.cloud.read(cx).screen.clone();
        screen.update(cx, |sc, _| {
            sc.set_reconnect_delay_for_test(Duration::from_millis(10))
        });
    });
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "account sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    view.update(cx, |s, cx| s.open_cloud("project-a".into(), cx));
    settle_cloud(&view, cx, "hosted project-a", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
    });
    draw(cx);
    (view, cx)
}

fn sync_sandbox(view: &Entity<Shell>, cx: &mut VisualTestContext, sandbox: &Value) {
    let parsed = po_client::cloud_access::computers::sandbox::read_sandbox(sandbox);
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.sync_sandbox("project-a", parsed, cx));
    });
    draw(cx);
}

#[gpui::test]
fn experiment_flag_and_a_present_screen_gate_the_header_computer_settings_tab_and_live_screen(
    cx: &mut TestAppContext,
) {
    let sandbox = Arc::new(Mutex::new(sandbox_json(false, false, true)));
    let sandbox_api = sandbox.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        Ok(if path.ends_with("/repository-context") {
            repository_context_json()
        } else if path.ends_with("/workbench/files") {
            json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]})
        } else if path.ends_with("/workbench") {
            json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_api.lock().unwrap().clone(),
                }
            })
        } else {
            json!({})
        })
    });
    let screen_ws: ScreenResponder = Arc::new(|_, _| Err(AuthError::Http(502)));

    let (view, cx) = open_cloud_project_window(cx, false, api, screen_ws);

    // Off by default: neither the Header's Computer nor its settings page.
    assert!(cx.debug_bounds("header-cloud-computer").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_shown(cx));
        let settings = s.dialogs.read(cx).settings.read(cx);
        assert!(!settings.page_available(Page::CloudComputer, cx));
    });

    // Turning the experiment on exposes the settings page, but a computer
    // without a desktop has no screen to offer.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|st| st.experimental.cloud_computer_screen = true, cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("header-cloud-computer").is_none());
    view.read_with(cx, |s, cx| {
        let settings = s.dialogs.read(cx).settings.read(cx);
        assert!(settings.page_available(Page::CloudComputer, cx));
    });

    // A computer with a desktop offers its Computer button in the Header
    // (never among the files), even with its stream turned off (the screen
    // then offers to turn it on).
    sync_sandbox(&view, cx, &sandbox_json(true, true, false));
    let button = cx.debug_bounds("header-cloud-computer").unwrap();
    let agent = cx.debug_bounds("header-agent").unwrap();
    assert!(button.center().y > agent.origin.y && button.center().y < agent.bottom());
    assert!(button.origin.x < agent.origin.x);
    assert!(cx.debug_bounds("cloud-screen-card").is_none());

    // Pressing it opens the Cloud Computer screen in the main area and gates
    // the underlying editor area.
    click_selector(cx, "header-cloud-computer");
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).screen_shown(cx));
        assert!(s.editor_gate(cx).modal);
    });
    assert!(cx.debug_bounds("cloud-screen-stream-on").is_some());

    // The screen goes away with the desktop: it closes, and the shell hears it.
    let changes = Arc::new(AtomicUsize::new(0));
    let heard = changes.clone();
    let screen = view.read_with(cx, |s, cx| s.cloud.read(cx).screen.clone());
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&screen, move |_, event, _| {
            if *event == crate::features::screen::ScreenEvent::VisibilityChanged {
                heard.fetch_add(1, Ordering::AcqRel);
            }
        })
    });
    sync_sandbox(&view, cx, &sandbox_json(true, false, true));
    assert_eq!(changes.load(Ordering::Acquire), 1);
    assert!(cx.debug_bounds("header-cloud-computer").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_shown(cx));
        assert!(!s.editor_gate(cx).modal);
    });

    // A preview of the screen is offered too.
    sync_sandbox(
        &view,
        cx,
        &json!({
            "profile": "base",
            "next_profile": "base",
            "features": [{
                "id": "screen_stream", "installed": false, "enabled": true,
                "preview": true, "transport": "vnc",
            }]
        }),
    );
    assert!(cx.debug_bounds("header-cloud-computer").is_some());
    click_selector(cx, "header-cloud-computer");
    assert!(cx.debug_bounds("cloud-screen-notice").is_some());

    // Turning the experiment off immediately closes the screen and hides the
    // Header's Computer.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|st| st.experimental.cloud_computer_screen = false, cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("header-cloud-computer").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_shown(cx));
        assert!(!s.editor_gate(cx).modal);
    });
}

#[gpui::test]
fn screen_notices_drive_stream_toggle_and_asleep_wake(cx: &mut TestAppContext) {
    let sandbox = Arc::new(Mutex::new(sandbox_json(true, true, false)));
    let asleep = Arc::new(AtomicBool::new(true));
    let patches: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let workbench_opens = Arc::new(AtomicUsize::new(0));

    let sandbox_api = sandbox.clone();
    let asleep_api = asleep.clone();
    let patches_api = patches.clone();
    let opens_api = workbench_opens.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/sandbox") {
            let body = req.body.clone().unwrap_or_default();
            patches_api.lock().unwrap().push(body.clone());
            let next = if body.get("desktop") == Some(&Value::Bool(true)) {
                // Desktop requested, image still rebuilding (pending = true).
                sandbox_json(true, false, true)
            } else if body.get("screen_stream") == Some(&Value::Bool(true)) {
                sandbox_json(true, true, true)
            } else {
                sandbox_api.lock().unwrap().clone()
            };
            *sandbox_api.lock().unwrap() = next.clone();
            return Ok(next);
        }
        if path.ends_with("/workbench/screen/session") {
            if asleep_api.load(Ordering::Acquire) {
                // A generic 409 can mean a conflict. Only the typed response
                // for a stopped workspace should offer to wake this computer.
                return Err(AuthError::Service(
                    409,
                    po_client::cloud_access::account::ServiceCode::NotRunning,
                ));
            }
            return Ok(json!({
                "ticket": "tok-1",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            }));
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench") {
            opens_api.fetch_add(1, Ordering::AcqRel);
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_api.lock().unwrap().clone(),
                }
            }));
        }
        Ok(json!({}))
    });

    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    click_selector(cx, "header-cloud-computer");

    // 1. A desktop with its stream off -> clicking "Show screen" sends {"screen_stream": true}
    //    and hits 409 Asleep -> shows "Wake it".
    assert!(cx.debug_bounds("cloud-screen-stream-on").is_some());

    click_selector(cx, "cloud-screen-stream-on");
    settle_screen(&view, cx, "asleep 409 state", &|s, cx| {
        s.cloud.read(cx).screen.read(cx).is_asleep_for_test()
    });
    assert_eq!(
        patches.lock().unwrap().last(),
        Some(&json!({"screen_stream": true}))
    );
    assert!(cx.debug_bounds("cloud-screen-wake").is_some());

    // 2. Its "Wake it" wakes/reopens the workspace and streams live RFB frames.
    let opens_before = workbench_opens.load(Ordering::Acquire);
    asleep.store(false, Ordering::Release);
    click_selector(cx, "cloud-screen-wake");
    settle_screen(&view, cx, "woken live RFB frame", &|s, cx| {
        workbench_opens.load(Ordering::Acquire) > opens_before
            && s.cloud.read(cx).screen_shown(cx)
            && s.cloud.read(cx).screen.read(cx).has_live_frame()
    });
    assert!(cx.debug_bounds("cloud-screen-wake").is_none());
    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn live_rfb_stream_auto_reconnects_three_times_recovers_on_retry_and_closes_on_file_open(
    cx: &mut TestAppContext,
) {
    let tickets_minted = Arc::new(AtomicUsize::new(0));
    let tickets_api = tickets_minted.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/screen/session") {
            let n = tickets_api.fetch_add(1, Ordering::AcqRel) + 1;
            return Ok(json!({
                "ticket": format!("single-use-{n}"),
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            }));
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench/file") {
            return Ok(json!({
                "name": "cloud.md", "kind": "file", "size": 8,
                "content_base64": "IyBDbG91ZAo=",
                "revision": "dbfd7f950eb43c7ee2e1118e160ea8c5f16a424c4a826563564a3af0dab88cd5",
            }));
        }
        if path.ends_with("/workbench") {
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            }));
        }
        Ok(json!({}))
    });

    let healthy = Arc::new(AtomicBool::new(true));
    let hold_first = Arc::new(AtomicBool::new(true));
    let hold_recovered = Arc::new(AtomicBool::new(true));
    let seen_protocols: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));

    let healthy_ws = healthy.clone();
    let hold_first_ws = hold_first.clone();
    let hold_rec_ws = hold_recovered.clone();
    let protos_ws = seen_protocols.clone();
    let ws_calls = Arc::new(AtomicUsize::new(0));
    let ws_calls_ref = ws_calls.clone();
    let (pause, paused) = async_channel::bounded(1);

    let screen_ws: ScreenResponder = Arc::new(move |_, protocols| {
        protos_ws
            .lock()
            .unwrap()
            .push(vec![protocols.0.to_owned(), protocols.1.to_owned()]);
        let call = ws_calls_ref.fetch_add(1, Ordering::AcqRel) + 1;
        if !healthy_ws.load(Ordering::Acquire) {
            // Hold the second handshake until the UI has observed the gap.
            let (client_sock, server) = ScreenSocket::pair();
            if call == 2 {
                assert!(pause.try_send(server).is_ok());
            }
            return Ok(client_sock);
        }
        let (client_sock, server_sock) = ScreenSocket::pair();
        let hold = if call == 1 {
            hold_first_ws.clone()
        } else {
            hold_rec_ws.clone()
        };
        spawn_rfb_frame_server(server_sock, hold);
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    click_selector(cx, "header-cloud-computer");

    // Initial connection succeeds and renders a 4x2 frame.
    settle_screen(&view, cx, "initial RFB frame", &|s, cx| {
        s.cloud.read(cx).screen.read(cx).has_live_frame()
            && s.cloud.read(cx).screen.read(cx).frame_dimensions() == Some((4, 2))
    });
    assert_eq!(tickets_minted.load(Ordering::Acquire), 1);

    // Force disconnect and make subsequent attempts fail: MachineScreen must auto-reconnect
    // three times with a fresh single-use ticket each time before Failed.
    click_selector(cx, "cloud-screen-toolbar-control");
    view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_interactive(cx)));
    healthy.store(false, Ordering::Release);
    hold_first.store(false, Ordering::Release);
    settle_screen(
        &view,
        cx,
        "old frame is display-only during retry",
        &|s, cx| !paused.is_empty() && !s.cloud.read(cx).screen.read(cx).has_live_frame(),
    );
    assert!(cx.debug_bounds("cloud-screen-reconnecting").is_some());
    assert!(cx.debug_bounds("cloud-screen-turning").is_some());
    assert!(cx.debug_bounds("cloud-screen-connecting").is_none());
    assert!(cx.debug_bounds("cloud-screen-take-control").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx))
    });
    drop(paused.try_recv().unwrap());

    settle_screen(&view, cx, "3x auto-reconnect exhaustion", &|s, cx| {
        s.cloud.read(cx).screen.read(cx).is_failed_for_test()
    });
    assert_eq!(tickets_minted.load(Ordering::Acquire), 4);
    assert!(cx.debug_bounds("cloud-screen-reconnecting").is_none());
    assert!(cx.debug_bounds("cloud-screen-turning").is_none());
    {
        let protos = seen_protocols.lock().unwrap();
        assert_eq!(protos.len(), 4);
        assert_eq!(
            protos[0],
            vec![
                "puppyone.screen.v1".to_owned(),
                "puppyone.screen.ticket.single-use-1".to_owned()
            ]
        );
        assert_eq!(
            protos[3],
            vec![
                "puppyone.screen.v1".to_owned(),
                "puppyone.screen.ticket.single-use-4".to_owned()
            ]
        );
    }

    // Clicking "Reconnect" mints ticket #5 and recovers the live VNC viewport!
    assert!(cx.debug_bounds("cloud-screen-retry").is_some());
    healthy.store(true, Ordering::Release);
    click_selector(cx, "cloud-screen-retry");
    settle_screen(&view, cx, "recovered RFB frame", &|s, cx| {
        s.cloud.read(cx).screen.read(cx).has_live_frame()
    });
    assert_eq!(tickets_minted.load(Ordering::Acquire), 5);

    // Opening a file from the Explorer closes the screen back to the files,
    // with the editor ungated and the stream kept for the Header's preview.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("cloud.md")), w, cx);
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_shown(cx));
        assert!(!s.editor_gate(cx).modal);
    });
    settle_screen(&view, cx, "opened cloud document", &|s, cx| {
        assert!(
            s.files(cx).error.is_none(),
            "file opening error: {:?}",
            s.files(cx).error
        );
        s.files(cx).document.is_some()
    });
    view.read_with(cx, |s, cx| {
        let files = s.files(cx);
        assert!(files.error.is_none(), "cloud file response must be valid");
        assert_eq!(files.document.as_ref().unwrap().text, "# Cloud\n");
    });
    assert!(cx.debug_bounds("cloud-screen-live").is_none());
    assert!(cx.debug_bounds("cloud-screen-card").is_none());
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).screen.read(cx).has_live_frame());
    });
    assert_eq!(tickets_minted.load(Ordering::Acquire), 5);

    // The fixture supplies a valid file response, so no file-error modal
    // needs to be dismissed before reopening the same stream from the Header.
    draw(cx);
    view.read_with(cx, |s, cx| assert!(!s.modal(cx)));
    click_selector(cx, "header-cloud-computer");
    view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_shown(cx)));
    assert_screen_on_stage(cx);
    assert_eq!(tickets_minted.load(Ordering::Acquire), 5);

    // A window of another shape scales the screen; its shape and margin stay.
    cx.simulate_resize(size(px(900.), px(900.)));
    draw(cx);
    assert_screen_on_stage(cx);

    hold_recovered.store(false, Ordering::Release);
}

#[gpui::test]
fn explicit_take_control_gates_rfb_input_and_releases_on_escape_or_button(cx: &mut TestAppContext) {
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/screen/session") {
            return Ok(json!({
                "ticket": "tok-takeover",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            }));
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench") {
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            }));
        }
        Ok(json!({}))
    });

    let hold_open = Arc::new(AtomicBool::new(true));
    let pointer_packets = Arc::new(AtomicUsize::new(0));
    let hold_ws = hold_open.clone();
    let pointer_ws = pointer_packets.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        let hold = hold_ws.clone();
        let pointers = pointer_ws.clone();
        std::thread::spawn(move || {
            block_on_rfb(async move {
                if server_sock.send(b"RFB 003.008\n".to_vec()).await.is_err() {
                    return;
                }
                if server_sock.recv().await.is_none() {
                    return;
                }
                if server_sock.send(vec![1, 1]).await.is_err() {
                    return;
                }
                if server_sock.recv().await.is_none() {
                    return;
                }
                if server_sock.send(0u32.to_be_bytes().to_vec()).await.is_err() {
                    return;
                }
                if server_sock.recv().await.is_none() {
                    return;
                }
                let mut init = Vec::new();
                init.extend_from_slice(&4u16.to_be_bytes());
                init.extend_from_slice(&2u16.to_be_bytes());
                init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
                init.extend_from_slice(&2u32.to_be_bytes());
                init.extend_from_slice(b"po");
                if server_sock.send(init).await.is_err() {
                    return;
                }
                if server_sock.recv().await.is_none() {
                    return;
                }
                let mut update = vec![0, 0];
                update.extend_from_slice(&1u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&4u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&0i32.to_be_bytes());
                for _ in 0..8 {
                    update.extend_from_slice(&[0x33, 0x66, 0x99, 0xff]);
                }
                let _ = server_sock.send(update).await;

                let (tx, rx) = server_sock.into_split();
                let _keep_tx = tx;
                while hold.load(Ordering::Acquire) {
                    let Some(pkt) = rx.recv().await else {
                        break;
                    };
                    if pkt.len() == 6 && pkt[0] == 5 {
                        pointers.fetch_add(1, Ordering::AcqRel);
                    }
                }
            });
        });
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    click_selector(cx, "header-cloud-computer");
    settle_screen(&view, cx, "live RFB frame", &|s, cx| {
        s.cloud.read(cx).screen.read(cx).has_live_frame()
    });
    draw(cx);

    // The first click is local, even away from the caption. Only a new press
    // after takeover may reach the remote desktop.
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx));
    });
    let target = cx.debug_bounds("cloud-screen-take-control").unwrap();
    let live = cx.debug_bounds("cloud-screen-live").unwrap();
    let caption = cx.debug_bounds("cloud-screen-control-hint").unwrap();
    assert!(caption.size.width < target.size.width);
    let probe_pt = point(live.origin.x + px(40.), live.origin.y + px(40.));
    let stage = cx.debug_bounds("cloud-screen-stage").unwrap();
    let margin_pt = point(stage.origin.x + px(8.), stage.center().y);
    assert!(target.contains(&probe_pt) && !caption.contains(&probe_pt));
    assert!(!target.contains(&margin_pt));
    cx.simulate_click(margin_pt, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx))
    });
    cx.simulate_mouse_down(probe_pt, MouseButton::Left, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx))
    });
    cx.simulate_mouse_up(probe_pt, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(pointer_packets.load(Ordering::Acquire), 0);
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).screen_interactive(cx));
    });
    assert!(cx.debug_bounds("cloud-screen-release-control").is_some());
    assert!(cx.debug_bounds("cloud-screen-take-control").is_none());

    // The margin around the screen is not the desktop.
    cx.simulate_click(margin_pt, Modifiers::none());
    draw(cx);
    std::thread::sleep(Duration::from_millis(25));
    assert_eq!(pointer_packets.load(Ordering::Acquire), 0);

    cx.simulate_click(probe_pt, Modifiers::none());
    settle_screen(&view, cx, "forwarded RFB pointer packet", &|_, _| {
        pointer_packets.load(Ordering::Acquire) >= 2
    });

    // 3. `Escape` exits takeover without closing Full-Pane screen.
    command(&view, cx, Command::Escape);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).screen_shown(cx));
        assert!(!s.cloud.read(cx).screen_interactive(cx));
    });
    assert!(cx.debug_bounds("cloud-screen-take-control").is_some());

    // 4. Re-taking control and clicking `Release control` also exits takeover cleanly.
    click_selector(cx, "cloud-screen-take-control");
    view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_interactive(cx)));
    click_selector(cx, "cloud-screen-release-control");
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx))
    });

    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn an_agent_at_work_marks_the_header_computer_and_its_preview_names_it(cx: &mut TestAppContext) {
    let at = |secs: i64| {
        chrono::DateTime::from_timestamp_millis(crate::clock::now_ms() + secs * 1000)
            .unwrap_or_default()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        Ok(if path.ends_with("/workbench/screen/session") {
            json!({
                "ticket": "tok-agent",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            })
        } else if path.ends_with("/agent-links") {
            json!({"links": [], "pending": [], "connections": [{
                "id": "claude", "name": "Claude Code", "admission": "sign_in",
                "grant_id": "g-claude", "connected_at": at(-3600),
            }]})
        } else if path.ends_with("/access/sessions") {
            json!([{"grant_id": "g-claude", "state": "active", "created_at": at(-60),
                "closed_at": null, "lease_until": at(60), "commands_running": 1,
                "last_command_at": at(-1)}])
        } else if path.ends_with("/repository-context") {
            repository_context_json()
        } else if path.ends_with("/workbench/files") {
            json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]})
        } else if path.ends_with("/workbench") {
            json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            })
        } else {
            json!({})
        })
    });
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    settle_screen(
        &view,
        cx,
        "a live frame while Claude Code works",
        &|s, cx| {
            let screen = s.cloud.read(cx).screen.read(cx);
            screen.has_live_frame() && screen.operator_for_lab().is_some()
        },
    );
    draw(cx);

    // The Header's Computer says someone works there; nothing about the
    // computer is left among the files.
    assert!(cx.debug_bounds("header-cloud-computer-working").is_some());
    assert!(cx.debug_bounds("cloud-screen-card").is_none());
    assert!(cx.debug_bounds("cloud-screen-live").is_none());
    view.read_with(cx, |s, cx| {
        let screen = s.cloud.read(cx).screen.read(cx);
        assert_eq!(
            screen.operator_for_lab().map(|n| n.as_ref()),
            Some("Claude Code")
        );
        assert_eq!(screen.status_line(cx).as_ref(), "Claude Code is using it");
        assert!(!s.cloud.read(cx).screen_shown(cx));
    });

    // Resting on it previews the live desktop after a moment, and the
    // preview leaves with the pointer.
    let button = cx.debug_bounds("header-cloud-computer").unwrap();
    let rest = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        draw(cx);
    };
    cx.simulate_mouse_move(button.center(), None, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-computer-peek").is_none());
    rest(cx, 350);
    let peek = cx.debug_bounds("cloud-computer-peek").unwrap();
    assert!(peek.origin.y > button.origin.y);
    assert!(peek.right() <= button.right() + px(1.));
    cx.simulate_mouse_move(point(px(400.), px(500.)), None, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-computer-peek").is_none());

    // Pressed, the screen stands on the main area and no preview covers it.
    click_selector(cx, "header-cloud-computer");
    view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_shown(cx)));
    assert_screen_on_stage(cx);
    cx.simulate_mouse_move(button.center(), None, Modifiers::none());
    rest(cx, 350);
    assert!(cx.debug_bounds("cloud-computer-peek").is_none());
    // Pressed again, it goes back to the files.
    click_selector(cx, "header-cloud-computer");
    view.read_with(cx, |s, cx| assert!(!s.cloud.read(cx).screen_shown(cx)));

    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn settings_computer_page_loads_workbench_and_syncs_live_screen(cx: &mut TestAppContext) {
    let sandbox = Arc::new(Mutex::new(sandbox_json(true, true, true)));
    let sandbox_api = sandbox.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/sandbox") {
            let body = req.body.clone().unwrap_or_default();
            let stream_on = body
                .get("screen_stream")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let next = sandbox_json(true, true, stream_on);
            *sandbox_api.lock().unwrap() = next.clone();
            return Ok(next);
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench") {
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_api.lock().unwrap().clone(),
                }
            }));
        }
        Ok(json!({}))
    });
    let screen_ws: ScreenResponder = Arc::new(|_, _| Err(AuthError::Http(502)));

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    view.update_in(cx, |s, w, cx| s.open_settings(Page::CloudComputer, w, cx));
    settle_cloud(&view, cx, "Computer settings page loaded", &|s, cx| {
        s.dialogs.read(cx).settings.read(cx).cloud_computer_state()
            == Some((true, true, false, false))
    });

    // Toggling "Show screen" off in Settings updates the backend and syncs WindowCloud.screen!
    click_selector(cx, "cloud-computer-stream-toggle");
    settle_cloud(&view, cx, "Show screen toggled off", &|s, cx| {
        s.dialogs.read(cx).settings.read(cx).cloud_computer_state()
            == Some((true, false, false, false))
            && s.cloud.read(cx).screen.read(cx).availability_for_test()
                == ScreenAvailability::StreamOff
    });
}

#[gpui::test]
fn ade_view_embeds_live_cloud_screen_in_right_drawer_beside_agent_bench(cx: &mut TestAppContext) {
    check_agent_screen(cx, false);
}

#[gpui::test]
fn afterglow_docked_screen_follows_the_measured_viewport_and_keeps_its_stream(
    cx: &mut TestAppContext,
) {
    check_agent_screen(cx, true);
}

fn check_agent_screen(cx: &mut TestAppContext, custom: bool) {
    let api: Responder = Arc::new(|req| {
        let path = req.path.as_str();
        Ok(if path.ends_with("/workbench/screen/session") {
            json!({
                "ticket": "tok-ade",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            })
        } else if path.ends_with("/repository-context") {
            repository_context_json()
        } else if path.ends_with("/workbench/files") {
            json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]})
        } else if path.ends_with("/workbench") {
            json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            })
        } else {
            json!({})
        })
    });
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let connections = Arc::new(AtomicUsize::new(0));
    let opened = connections.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        opened.fetch_add(1, Ordering::AcqRel);
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    // Switch to ADE View and open the right Context Drawer on Screen.
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    let files = cx.debug_bounds("inspector-tab-files").unwrap();
    let screen = cx.debug_bounds("inspector-tab-screen").unwrap();
    let more = cx.debug_bounds("inspector-computer-more").unwrap();
    let assert_selected =
        |cx: &mut VisualTestContext, selected: Bounds<Pixels>, other: Bounds<Pixels>| {
            assert_eq!(cx.debug_bounds("inspector-tab-files"), Some(files));
            assert_eq!(cx.debug_bounds("inspector-tab-screen"), Some(screen));
            let label = cx.debug_bounds("inspector-selected-resource").unwrap();
            assert!(selected.contains(&label.center()));
            assert!(!other.contains(&label.center()));
            let resources = cx.debug_bounds("inspector-resource-row").unwrap();
            assert!(resources.contains(&files.center()) && resources.contains(&screen.center()));
            assert!(cx.debug_bounds("inspector-device-connect").is_none());
            assert!(cx.debug_bounds("inspector-device-iphone").is_none());
        };
    if !custom {
        assert_selected(cx, files, screen);
        let search = cx.debug_bounds("ade-files-search-toggle").unwrap();
        let toggle = cx.debug_bounds("inspector-computer-identity").unwrap();
        assert!(
            files.right() <= screen.left()
                && screen.right() < search.left()
                && (search.center().y - files.center().y).abs() <= px(0.5)
                && more.bottom() <= search.top()
                && more.right() <= toggle.left()
        );
        assert!(cx.debug_bounds("inspector-expand-screen").is_none());
    }
    assert!(cx.debug_bounds("inspector-tab-changes").is_none());

    let screen_tab = cx.debug_bounds("inspector-tab-screen").unwrap().center();
    cx.simulate_click(screen_tab, Modifiers::none());
    settle_screen(&view, cx, "ADE View drawer MachineScreen", &|s, cx| {
        s.right_shows(Surface::Screen, cx)
            && s.cloud.read(cx).screen_shown(cx)
            && s.cloud.read(cx).screen.read(cx).has_live_frame()
    });

    if !custom {
        cx.simulate_mouse_move(files.center(), None, Modifiers::none());
        draw(cx);
        assert_selected(cx, screen, files);
        assert!(cx.debug_bounds("ade-files-search-toggle").is_none());
        assert!(cx.debug_bounds("inspector-expand-screen").is_some());
        click_selector(cx, "inspector-computer-more");
        assert!(cx.debug_bounds("inspector-menu-display-options").is_some());
        assert!(cx.debug_bounds("inspector-menu-view-grid").is_none());
        cx.simulate_keystrokes("escape");
        draw(cx);
        click_selector(cx, "inspector-expand-screen");
        assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_some());
        click_selector(cx, "cloud-screen-expand");
        assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_none());
    }

    // MachineScreen renders inside the right Context Drawer rather than covering
    // AgentBench on the main canvas.
    let layout = view.read_with(cx, |s, _| s.frame.layout);
    let stage = cx
        .debug_bounds("cloud-screen-stage")
        .expect("cloud-screen-stage mounts inside the right drawer");
    assert!(
        f32::from(stage.origin.x) >= layout.auxiliary.x - 1.0,
        "MachineScreen stage x ({:?}) must stay inside right drawer ({:?})",
        stage.origin.x,
        layout.auxiliary
    );
    let live = cx
        .debug_bounds("cloud-screen-live")
        .expect("live MachineScreen frame renders inside the right drawer");
    assert!(
        f32::from(live.origin.x) >= layout.auxiliary.x - 1.0,
        "live screen frame x ({:?}) must stay inside right drawer ({:?})",
        live.origin.x,
        layout.auxiliary
    );

    if !custom {
        use crate::app::sessions::Machine;
        let count = connections.load(Ordering::Acquire);
        click_selector(cx, "cloud-screen-toolbar-control");
        view.update_in(cx, |s, window, cx| {
            assert!(s.cloud.read(cx).screen_interactive(cx));
            let generation = s.active_context(cx).generation();
            s.sessions_event(
                &crate::app::sessions::SessionsEvent::Activated { generation },
                window,
                cx,
            );
            // Check before the drawer observer can repair an accidental close.
            assert!(s.cloud.read(cx).screen_shown(cx));
            assert!(!s.cloud.read(cx).screen_interactive(cx));
            assert!(s.cloud.read(cx).screen.read(cx).has_live_frame());
        });
        draw(cx);
        assert_eq!(cx.debug_bounds("cloud-screen-live").unwrap(), live);
        assert_eq!(connections.load(Ordering::Acquire), count);
        cx.update(|_, cx| crate::features::flags::enable_overview_fixture(cx));
        command(&view, cx, Command::ToggleOverview);
        draw(cx);
        assert!(cx.debug_bounds("cloud-screen-stage").is_none());
        view.read_with(cx, |s, cx| {
            use crate::features::screen::Glance;
            let screen = s.cloud.read(cx).screen.read(cx);
            let glance = |m: &Machine| screen.glance(m, 0., cx);
            assert!(matches!(
                glance(&Machine::cloud("project-a")),
                Glance::Live(_)
            ));
            assert!(!matches!(
                glance(&Machine::cloud("project-b")),
                Glance::Live(_)
            ));
            assert!(matches!(glance(&Machine::Local), Glance::Here));
        });
        let tile = cx.debug_bounds("ade-overview-screen-project-a").unwrap();
        cx.simulate_click(tile.center(), Modifiers::none());
        draw(cx);
        // Clicking the tile zooms project-a in place inside Home and reuses its live stream.
        assert!(cx.debug_bounds("ade-overview-focus").is_some());
        assert!(cx.debug_bounds("cloud-screen-live").is_some());
        assert_eq!(
            connections.load(Ordering::Acquire),
            count,
            "overview focus reuses the stream"
        );
        let viewport = cx.debug_bounds("ade-overview-focus-stage").unwrap();
        let live = cx.debug_bounds("cloud-screen-live").unwrap();
        let controls = cx.debug_bounds("cloud-screen-toolbar").unwrap();
        assert_eq!(cx.debug_bounds("cloud-screen-stage").unwrap(), viewport);
        let bezel = cx.debug_bounds("cloud-screen-bezel").unwrap();
        assert_eq!(
            bezel.size.width, viewport.size.width,
            "Home already pads the stage"
        );
        assert_centered_ade_monitor(cx);
        assert!(cx.debug_bounds("ade-overview-ribbon").unwrap().bottom() <= viewport.top());
        assert!(cx.debug_bounds("ade-overview-mini-project-a").is_none());
        view.read_with(cx, |s, cx| {
            let screen = s.cloud.read(cx).screen.read(cx);
            assert!(screen.pointer_at(live.center()).is_some());
            assert!(screen.pointer_at(controls.center()).is_none());
        });
        // Escape returns to the wall; only a computer navigation opens the drawer.
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("ade-overview-grid").is_some());
        view.update_in(cx, |s, w, cx| {
            s.enter_computer(&Machine::cloud("project-a"), w, cx)
        });
        draw(cx);
        assert!(cx.debug_bounds("cloud-screen-live").is_some());
        assert_eq!(
            connections.load(Ordering::Acquire),
            count,
            "leaving overview reuses the stream"
        );
        // Leaving the machine keeps a labeled still for the overview, nothing live.
        view.update(cx, |s, cx| {
            let screen = s.cloud.read(cx).screen.clone();
            screen.update(cx, |screen, cx| screen.set_target(None, cx));
        });
        view.read_with(cx, |s, cx| {
            use crate::features::screen::Glance;
            let screen = s.cloud.read(cx).screen.read(cx);
            assert!(matches!(
                screen.glance(&Machine::cloud("project-a"), 0., cx),
                Glance::Last(..)
            ));
        });
        assert_eq!(connections.load(Ordering::Acquire), count);
    }
    if custom {
        let count = connections.load(Ordering::Acquire);
        use_afterglow(&view, cx, true);
        assert!(cx.debug_bounds("drawer-screen-page").is_some());
        for width in [1120., 1280.] {
            cx.simulate_resize(size(px(width), px(820.)));
            draw(cx);
            let stage = cx.debug_bounds("cloud-screen-stage").unwrap();
            let display = cx.debug_bounds("cloud-screen-live").unwrap();
            let action = cx.debug_bounds("cloud-screen-toolbar-control").unwrap();
            assert!(stage.top() >= action.bottom(), "{stage:?} {action:?}");
            assert!(
                f32::from(display.center().y - stage.center().y).abs() < 1.1,
                "display {display:?} must be centered in {stage:?}"
            );
            assert!(
                display.left() >= stage.left()
                    && display.right() <= stage.right()
                    && display.top() >= stage.top()
                    && display.bottom() <= stage.bottom(),
                "{stage:?} {display:?}"
            );
            view.read_with(cx, |s, cx| {
                let screen = s.cloud.read(cx).screen.read(cx);
                assert!(screen.has_live_frame());
                let destination = screen.drawer_display(s.frame.layout.auxiliary);
                assert_eq!(point(px(destination.x), px(destination.y)), display.origin);
                assert_eq!(size(px(destination.w), px(destination.h)), display.size);
                assert_eq!(screen.pointer_at(action.center()), None);
                assert_eq!(
                    screen.pointer_at(display.origin + point(px(1.), px(1.))),
                    Some((0, 0))
                );
                assert_eq!(
                    screen.pointer_at(point(display.right() - px(1.), display.top() + px(1.))),
                    Some((3, 0))
                );
                assert_eq!(
                    screen.pointer_at(point(display.left() + px(1.), display.bottom() - px(1.))),
                    Some((0, 1))
                );
                assert_eq!(
                    screen.pointer_at(point(display.center().x, display.top() - px(2.))),
                    None
                );
                assert_eq!(
                    screen.pointer_at(display.bottom_right() - point(px(1.), px(1.))),
                    Some((3, 1))
                );
            });
        }
        click_selector(cx, "cloud-screen-toolbar-control");
        view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_interactive(cx)));
        click_selector(cx, "cloud-screen-release-control");
        view.read_with(cx, |s, cx| {
            assert!(!s.cloud.read(cx).screen_interactive(cx))
        });
        click_selector(cx, "cloud-screen-screenshot");
        assert!(cx.read_from_clipboard().is_some());
        click_selector(cx, "cloud-screen-expand");
        assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_some());
        let picture = cx.debug_bounds("cloud-screen-live").unwrap();
        cx.simulate_click(
            picture.bottom_right() - point(px(6.), px(6.)),
            Modifiers::none(),
        );
        draw(cx);
        assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_some());
        view.read_with(cx, |s, cx| assert!(s.cloud.read(cx).screen_interactive(cx)));
        click_selector(cx, "cloud-screen-release-control");
        click_selector(cx, "cloud-screen-expand");
        assert!(cx.debug_bounds("drawer-screen-page").is_some());
        assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_none());
        assert_eq!(connections.load(Ordering::Acquire), count);
    }

    // Switching back to Files closes MachineScreen cleanly.
    let files_tab = cx.debug_bounds("inspector-tab-files").unwrap().center();
    cx.simulate_click(files_tab, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
        assert!(!s.cloud.read(cx).screen_shown(cx));
    });

    if !custom {
        assert_selected(cx, files, screen);
    }

    // Reopen Screen, then simulate a Cloud Computer whose Screen is not yet
    // activated: the Screen tab stays beside Files and shows the Activate Screen
    // prompt instead of a live stream.
    let screen_tab = cx.debug_bounds("inspector-tab-screen").unwrap().center();
    cx.simulate_click(screen_tab, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Screen, cx));
    });
    sync_sandbox(&view, cx, &sandbox_json(false, false, false));
    draw(cx);
    assert!(
        cx.debug_bounds("inspector-tab-screen").is_some(),
        "Cloud Computer keeps the Screen tab beside Files while unactivated"
    );
    assert!(
        cx.debug_bounds("inspector-screen-activate").is_some(),
        "unactivated Cloud Computer Screen tab renders the Activate Screen view"
    );
    assert!(cx.debug_bounds("inspector-activate-screen").is_some());
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Screen, cx));
        assert!(!s.cloud.read(cx).screen_shown(cx));
    });

    // A temporary settings visit restores the same Screen, without requesting
    // activation. This return path must also work with a custom drawer header.
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |sidebar, cx| sidebar.open_computer_settings(cx));
    });
    draw(cx);
    let back = cx.debug_bounds("inspector-settings-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-screen-activate").is_some());
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Screen, cx));
        assert!(!s.cloud.read(cx).screen_shown(cx));
    });

    // Turning off the Cloud Computer Screen experimental flag hides the Screen
    // tab and falls back cleanly to Files.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|state| state.experimental.cloud_computer_screen = false, cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn ade_drawer_one_click_install_screen_handles_paid_gate_and_live_upgrade(cx: &mut TestAppContext) {
    let paid = Arc::new(AtomicBool::new(false));
    let paid_api = paid.clone();
    let sandbox = Arc::new(Mutex::new(sandbox_json(false, false, false)));
    let sandbox_api = sandbox.clone();
    let saw_apply_now = Arc::new(AtomicBool::new(false));
    let saw_apply_api = saw_apply_now.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/sandbox") {
            let body = req.body.clone().unwrap_or_default();
            if body.get("apply_now").and_then(Value::as_bool) == Some(true) {
                saw_apply_api.store(true, Ordering::Release);
            }
            if !paid_api.load(Ordering::Acquire) {
                return Err(AuthError::Http(402));
            }
            let upgraded = sandbox_json(true, true, true);
            *sandbox_api.lock().unwrap() = upgraded.clone();
            return Ok(upgraded);
        }
        if path.ends_with("/workbench/screen/session") {
            return Ok(json!({
                "ticket": "tok-upgrade",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            }));
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench") {
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_api.lock().unwrap().clone(),
                }
            }));
        }
        Ok(json!({}))
    });
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    // Unactivated Cloud Computer shows the Screen tab right beside Files;
    // clicking it reveals the in-place Activate Screen view.
    let files_tab = cx
        .debug_bounds("inspector-tab-files")
        .expect("Files tab visible");
    let screen_tab = cx
        .debug_bounds("inspector-tab-screen")
        .expect("Screen tab visible beside Files for Cloud Computer");
    assert!(
        files_tab.right() <= screen_tab.left(),
        "Files stays first even before Screen is activated"
    );
    cx.simulate_click(screen_tab.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-screen-activate").is_some());
    assert!(cx.debug_bounds("inspector-activate-screen").is_some());

    // A failed explicit installation opens the billing sheet once. Closing it
    // keeps the original tab and its manual retry action.
    click_selector(cx, "inspector-activate-screen");
    settle_screen(&view, cx, "unpaid 402 error surfaced", &|s, cx| {
        s.right_shows(Surface::Screen, cx)
            && s.cloud.read(cx).screen.read(cx).last_install_error()
                == Some(po_client::cloud_access::computers::sandbox::SandboxError::PlanRequired)
    });
    assert!(saw_apply_now.load(Ordering::Acquire));
    draw(cx);
    click_selector(cx, "billing-cancel");
    draw(cx);
    assert!(cx.debug_bounds("billing-cancel").is_none());
    assert!(cx.debug_bounds("inspector-upgrade-screen").is_some());

    // Once paid, activating upgrades live in place and transitions seamlessly
    // into the live Screen stream inside the same Screen tab.
    paid.store(true, Ordering::Release);
    click_selector(cx, "inspector-computer-more");
    assert!(cx.debug_bounds("inspector-menu-activate-screen").is_some());
    click_selector(cx, "inspector-menu-activate-screen");
    settle_screen(&view, cx, "live desktop upgrade opens Screen", &|s, cx| {
        s.right_shows(Surface::Screen, cx)
            && s.cloud.read(cx).screen_shown(cx)
            && s.cloud.read(cx).screen.read(cx).has_live_frame()
    });
    assert!(cx.debug_bounds("inspector-tab-screen").is_some());
    assert!(cx.debug_bounds("inspector-screen-activate").is_none());
    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn ade_unified_cloud_screen_gates_unpaid_and_streams_immediately_when_paid(
    cx: &mut TestAppContext,
) {
    let unified_unpaid = json!({
        "profile": "base",
        "next_profile": "base",
        "desktop_entitled": false,
        "settings": {},
        "features": [
            {"id": "desktop", "installed": true, "enabled": false, "preview": false, "reason": "not_entitled"},
            {"id": "screen_stream", "installed": true, "enabled": false, "preview": false, "reason": "requires", "transport": "vnc"},
            {"id": "browser", "installed": true, "enabled": false, "preview": false, "reason": "requires"},
        ]
    });
    let unified_paid = json!({
        "profile": "base",
        "next_profile": "base",
        "desktop_entitled": true,
        "settings": {},
        "features": [
            {"id": "desktop", "installed": true, "enabled": true, "preview": false, "reason": null},
            {"id": "screen_stream", "installed": true, "enabled": true, "preview": false, "reason": null, "transport": "vnc"},
            {"id": "browser", "installed": true, "enabled": true, "preview": false, "reason": null},
        ]
    });
    let sandbox = Arc::new(Mutex::new(unified_unpaid));
    let sandbox_api = sandbox.clone();
    let api: Responder = Arc::new(move |req| {
        let path = req.path.as_str();
        if path.ends_with("/workbench/screen/session") {
            return Ok(json!({
                "ticket": "tok-unified",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            }));
        }
        if path.ends_with("/repository-context") {
            return Ok(repository_context_json());
        }
        if path.ends_with("/workbench/files") {
            return Ok(json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]}));
        }
        if path.ends_with("/workbench") {
            return Ok(json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_api.lock().unwrap().clone(),
                }
            }));
        }
        Ok(json!({}))
    });
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    command(&view, cx, Command::ToggleFiles);
    draw(cx);

    // Files and background availability checks never open the billing sheet.
    assert!(cx.debug_bounds("billing-cancel").is_none());
    let screen_tab = cx
        .debug_bounds("inspector-tab-screen")
        .expect("Screen tab visible beside Files");
    cx.simulate_click(screen_tab.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-screen-activate").is_some());
    assert!(cx.debug_bounds("inspector-upgrade-screen").is_some());
    assert!(cx.debug_bounds("inspector-activate-screen").is_none());

    click_selector(cx, "billing-cancel");
    draw(cx);
    assert!(cx.debug_bounds("billing-cancel").is_none());
    // A cold tab can hand off its explicit request only to the same project.
    // A passive rebind, closing the tab, or changing projects must drop it.
    for (project, request, close, prompt) in [
        ("project-a", false, false, false),
        ("project-a", true, true, false),
        ("project-b", true, false, false),
        ("project-a", true, false, true),
    ] {
        view.update(cx, |s, cx| {
            let target = s
                .files(cx)
                .workspace
                .as_ref()
                .unwrap()
                .sandbox_target()
                .unwrap();
            let screen = s.cloud.read(cx).screen.clone();
            screen.update(cx, |screen, cx| {
                screen.set_target(None, cx);
                screen.set_pending_cloud_project(Some(project.into()), cx);
                screen.show(cx);
                if request {
                    screen.request_screen_access(cx);
                }
                if close {
                    screen.close(cx);
                }
                screen.set_target(Some(target), cx);
            });
        });
        draw(cx);
        assert_eq!(cx.debug_bounds("billing-cancel").is_some(), prompt);
        if prompt {
            click_selector(cx, "billing-cancel");
            draw(cx);
        }
    }
    // Once a paid seat has been verified, the same Screen tab streams immediately
    // with zero install button and zero machine restart.
    *sandbox.lock().unwrap() = unified_paid.clone();
    sync_sandbox(&view, cx, &unified_paid);
    settle_screen(
        &view,
        cx,
        "paid unified desktop streams immediately",
        &|s, cx| {
            s.right_shows(Surface::Screen, cx)
                && s.cloud.read(cx).screen_shown(cx)
                && s.cloud.read(cx).screen.read(cx).has_live_frame()
        },
    );
    assert!(cx.debug_bounds("inspector-screen-activate").is_none());
    assert!(cx.debug_bounds("cloud-screen-live").is_some());
    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn ade_screen_centers_with_its_toolbar_and_only_resizes_on_explicit_preset(
    cx: &mut TestAppContext,
) {
    let resize_requests: Arc<Mutex<Vec<(u16, u16)>>> = Arc::new(Mutex::new(Vec::new()));
    let resize_log = resize_requests.clone();
    let connect_count = Arc::new(AtomicUsize::new(0));
    let connect_log = connect_count.clone();
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let api: Responder = Arc::new(|req| {
        let path = req.path.as_str();
        Ok(if path.ends_with("/workbench/screen/session") {
            json!({
                "ticket": "tok-res",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            })
        } else if path.ends_with("/repository-context") {
            repository_context_json()
        } else if path.ends_with("/workbench/files") {
            json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]})
        } else if path.ends_with("/workbench") {
            json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            })
        } else {
            json!({})
        })
    });
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        connect_log.fetch_add(1, Ordering::AcqRel);
        let (client_sock, server_sock) = ScreenSocket::pair();
        let hold = hold_ws.clone();
        let log = resize_log.clone();
        std::thread::spawn(move || {
            block_on_rfb(async move {
                let _ = server_sock.send(b"RFB 003.008\n".to_vec()).await;
                let _ = server_sock.recv().await;
                let _ = server_sock.send(vec![1, 1]).await;
                let _ = server_sock.recv().await;
                let _ = server_sock.send(0u32.to_be_bytes().to_vec()).await;
                let _ = server_sock.recv().await;
                // ServerInit: 4x2 desktop.
                let mut init = Vec::new();
                init.extend_from_slice(&4u16.to_be_bytes());
                init.extend_from_slice(&2u16.to_be_bytes());
                init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
                init.extend_from_slice(&2u32.to_be_bytes());
                init.extend_from_slice(b"po");
                let _ = server_sock.send(init).await;
                let _ = server_sock.recv().await;
                // Send ExtendedDesktopSize + 4x2 Raw frame so SetDesktopSize is active.
                let mut update = vec![0, 0];
                update.extend_from_slice(&2u16.to_be_bytes());
                // Rect 1: ExtendedDesktopSize (-308) with screen id=1, flags=0.
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&4u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&(-308i32).to_be_bytes());
                update.extend_from_slice(&[1, 0, 0, 0]);
                update.extend_from_slice(&1u32.to_be_bytes());
                update.extend_from_slice(&[0; 8]);
                update.extend_from_slice(&0u32.to_be_bytes());
                // Rect 2: Raw 4x2 frame.
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&4u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&0i32.to_be_bytes());
                for _ in 0..8 {
                    update.extend_from_slice(&[0x33, 0x66, 0x99, 0xff]);
                }
                let _ = server_sock.send(update).await;

                while hold.load(Ordering::Acquire) {
                    if let Some(pkt) = server_sock.recv().await {
                        if pkt.len() >= 6 && pkt[0] == 251 {
                            let w = u16::from_be_bytes([pkt[2], pkt[3]]);
                            let h = u16::from_be_bytes([pkt[4], pkt[5]]);
                            log.lock().unwrap().push((w, h));
                        }
                    } else {
                        break;
                    }
                }
            });
        });
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    click_selector(cx, "inspector-tab-screen");
    settle_screen(
        &view,
        cx,
        "ADE screen live with initial 1024x768 default resize",
        &|s, cx| {
            s.right_shows(Surface::Screen, cx)
                && s.cloud.read(cx).screen_shown(cx)
                && s.cloud.read(cx).screen.read(cx).has_live_frame()
                && resize_requests.lock().unwrap().contains(&(1024, 768))
        },
    );
    draw(cx);

    // 1. Center the bezel and toolbar as a unit. Preserve the black side padding
    //    and the actual desktop aspect ratio inside the display.
    assert_centered_ade_monitor(cx);
    let stage = cx.debug_bounds("cloud-screen-stage").unwrap();
    let bezel = cx
        .debug_bounds("cloud-screen-bezel")
        .expect("rounded black bezel wraps the live screen");
    let live = cx.debug_bounds("cloud-screen-live").unwrap();
    let toolbar = cx
        .debug_bounds("cloud-screen-toolbar")
        .expect("restrained screen toolbar sits directly below the bezel");
    assert!(
        (f32::from(bezel.left() - stage.left()) - 16.).abs() <= 1.
            && (f32::from(stage.right() - bezel.right()) - 16.).abs() <= 1.
            && bezel.top() >= stage.top() + px(15.)
            && toolbar.bottom() <= stage.bottom() - px(15.),
        "rounded monitor and controls need outer padding: bezel={bezel:?} stage={stage:?}"
    );
    assert!(
        (f32::from(live.origin.x - bezel.origin.x) - 12.).abs() <= 1.
            && (f32::from(live.origin.y - bezel.origin.y) - 12.).abs() <= 1.
            && (f32::from(bezel.bottom_right().x - live.bottom_right().x) - 12.).abs() <= 1.
            && (f32::from(bezel.bottom_right().y - live.bottom_right().y) - 12.).abs() <= 1.,
        "the inner bezel must remain 12px on all sides: bezel={bezel:?} live={live:?}"
    );
    assert!(
        f32::from(toolbar.origin.y) >= f32::from(bezel.bottom()) + 4.
            && (f32::from(toolbar.origin.x - bezel.origin.x)).abs() <= 1.
            && (f32::from(toolbar.size.width - bezel.size.width)).abs() <= 1.,
        "toolbar sits flush below the black bezel band: toolbar={toolbar:?} bezel={bezel:?}"
    );

    // 2. Resizing the window must NOT send any automatic SetDesktopSize request.
    let before_window_resize = resize_requests.lock().unwrap().len();
    click_selector(cx, "cloud-screen-expand");
    assert!(cx.debug_bounds("cloud-screen-modal-backdrop").is_some());
    click_selector(cx, "cloud-screen-fullscreen-close");
    cx.simulate_resize(size(px(1080.), px(780.)));
    draw(cx);
    cx.run_until_parked();
    assert_eq!(
        resize_requests.lock().unwrap().len(),
        before_window_resize,
        "fullscreen and window resize must never auto-resize desktop resolution"
    );

    // 3. Low-frequency resolution presets live inside the `⋯` display menu; choosing 1920 × 1080 sends SetDesktopSize(1920, 1080).
    click_selector(cx, "cloud-screen-more-trigger");
    click_selector(cx, "cloud-screen-resolution-1920x1080");
    settle_screen(
        &view,
        cx,
        "manual 1920x1080 SetDesktopSize sent",
        &|_, _| resize_requests.lock().unwrap().contains(&(1920, 1080)),
    );

    // 4. High-frequency screenshot button copies a valid RGBA PNG (converted from BGRA) to clipboard.
    click_selector(cx, "cloud-screen-screenshot");
    let copied_img = cx
        .read_from_clipboard()
        .and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(img) => Some(img.clone()),
                _ => None,
            })
        })
        .expect("screenshot button writes a PNG image to clipboard");
    assert_eq!(copied_img.format, gpui::ImageFormat::Png);
    let decoded = image::load_from_memory(&copied_img.bytes)
        .expect("clipboard PNG bytes decode cleanly")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (4, 2));
    // RFB wire pixel was BGRA [0x33, 0x66, 0x99, 0xff] -> RGBA [0x99, 0x66, 0x33, 0xff].
    assert_eq!(decoded.get_pixel(0, 0).0, [0x99, 0x66, 0x33, 0xff]);

    // 5. High-frequency control toggle enters control without covering the screen, and releases cleanly.
    click_selector(cx, "cloud-screen-toolbar-control");
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).screen_interactive(cx));
    });
    let current_bezel = cx
        .debug_bounds("cloud-screen-bezel")
        .expect("outer bezel still rendered after resize");
    let release_bounds = cx
        .debug_bounds("cloud-screen-release-control")
        .expect("Release control button lives in the bottom toolbar");
    assert!(
        f32::from(release_bounds.origin.y) >= f32::from(current_bezel.bottom()),
        "Release control must sit in the bottom toolbar, never covering the live desktop: {release_bounds:?} vs {current_bezel:?}"
    );
    click_selector(cx, "cloud-screen-release-control");
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx));
    });

    // 6. Low-frequency Reconnect inside `⋯` triggers a fresh RFB stream connection.
    let before_reconnect = connect_count.load(Ordering::Acquire);
    click_selector(cx, "cloud-screen-more-trigger");
    click_selector(cx, "cloud-screen-reconnect");
    settle_screen(
        &view,
        cx,
        "menu reconnect establishes fresh RFB stream",
        &|s, cx| {
            connect_count.load(Ordering::Acquire) > before_reconnect
                && s.cloud.read(cx).screen.read(cx).has_live_frame()
        },
    );

    // 7. Hardware power switch sleeps the display (pausing VNC while keeping the monitor bezel
    //    mounted) and clicking the sleeping glass surface wakes the display and resumes VNC.
    let bezel_before_sleep = cx.debug_bounds("cloud-screen-bezel").unwrap();
    assert!(cx.debug_bounds("cloud-screen-led").is_some());
    click_selector(cx, "cloud-screen-power");
    view.read_with(cx, |s, cx| {
        let sc = s.cloud.read(cx).screen.read(cx);
        assert!(
            sc.is_display_sleeping(),
            "power button puts display to sleep"
        );
        assert!(!sc.has_live_frame(), "sleeping display pauses VNC stream");
    });
    assert!(
        cx.debug_bounds("cloud-screen-sleep-surface").is_some(),
        "sleeping monitor renders click-to-wake dark glass inside bezel"
    );
    // Physical monitor buttons stay mounted (dimmed & non-clickable) while the screen is off.
    assert!(cx.debug_bounds("cloud-screen-toolbar").is_some());
    assert!(cx.debug_bounds("cloud-screen-toolbar-control").is_some());
    assert!(cx.debug_bounds("cloud-screen-screenshot").is_some());
    assert!(cx.debug_bounds("cloud-screen-more-trigger").is_some());
    assert!(cx.debug_bounds("cloud-screen-power").is_some());
    // Clicking dimmed buttons while asleep does nothing (never takes control or opens menu).
    click_selector(cx, "cloud-screen-toolbar-control");
    click_selector(cx, "cloud-screen-more-trigger");
    view.read_with(cx, |s, cx| {
        assert!(!s.cloud.read(cx).screen_interactive(cx));
    });
    assert!(
        cx.debug_bounds("cloud-screen-resolution-1920x1080")
            .is_none()
    );
    let bezel_while_asleep = cx.debug_bounds("cloud-screen-bezel").unwrap();
    assert!(
        (f32::from(bezel_while_asleep.size.height - bezel_before_sleep.size.height)).abs() <= 1.,
        "monitor bezel keeps exact height while asleep"
    );

    let connects_before_wake = connect_count.load(Ordering::Acquire);
    click_selector(cx, "cloud-screen-sleep-surface");
    settle_screen(
        &view,
        cx,
        "clicking sleeping display wakes and resumes VNC",
        &|s, cx| {
            let sc = s.cloud.read(cx).screen.read(cx);
            !sc.is_display_sleeping()
                && connect_count.load(Ordering::Acquire) > connects_before_wake
                && sc.has_live_frame()
        },
    );
    assert!(cx.debug_bounds("cloud-screen-sleep-surface").is_none());
    hold_open.store(false, Ordering::Release);
}

#[gpui::test]
fn ade_screen_tab_mounts_monitor_stage_immediately_while_cloud_connecting(cx: &mut TestAppContext) {
    let hold_open = Arc::new(AtomicBool::new(true));
    let hold_ws = hold_open.clone();
    let api: Responder = Arc::new(|req| {
        let path = req.path.as_str();
        Ok(if path.ends_with("/workbench/screen/session") {
            json!({
                "ticket": "tok-connecting",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
            })
        } else if path.ends_with("/repository-context") {
            repository_context_json()
        } else if path.ends_with("/workbench/files") {
            json!({"entries": [{"name": "cloud.md", "kind": "file", "size": 5}]})
        } else if path.ends_with("/workbench") {
            json!({
                "workspace": {
                    "id": "ws-a",
                    "project_id": "project-a",
                    "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                    "state": "running",
                    "target_ref": "refs/heads/main",
                    "sandbox": sandbox_json(true, true, true),
                }
            })
        } else {
            json!({})
        })
    });
    let screen_ws: ScreenResponder = Arc::new(move |_, _| {
        let (client_sock, server_sock) = ScreenSocket::pair();
        spawn_rfb_frame_server(server_sock, hold_ws.clone());
        Ok(client_sock)
    });

    let (view, cx) = open_cloud_project_window(cx, true, api, screen_ws);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    command(&view, cx, Command::ToggleFiles);
    draw(cx);

    // Open Screen tab, then simulate cold-connecting Cloud Computer (target not yet attached).
    let screen_tab = cx
        .debug_bounds("inspector-tab-screen")
        .expect("Screen tab visible beside Files");
    cx.simulate_click(screen_tab.center(), Modifiers::none());
    draw(cx);
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.set_screen_target(None, cx));
    });
    draw(cx);

    // Must mount the full physical monitor chassis + connecting glass + toolbar on Frame 0,
    // NEVER the old centered "Connecting to Cloud Computer" placeholder page.
    assert!(
        cx.debug_bounds("inspector-screen-activate").is_none(),
        "connecting Cloud Computer must not render the placeholder activation card"
    );
    assert!(
        cx.debug_bounds("cloud-screen-bezel").is_some(),
        "monitor bezel must be prepared immediately while connecting"
    );
    assert!(
        cx.debug_bounds("cloud-screen-live").is_some(),
        "monitor screen glass must be mounted immediately while connecting"
    );
    assert!(
        cx.debug_bounds("cloud-screen-connecting").is_some(),
        "screen glass must display Connecting to this computer"
    );
    assert!(
        cx.debug_bounds("cloud-screen-turning").is_some(),
        "a still sentence looks like a computer that hangs"
    );
    assert!(
        cx.debug_bounds("cloud-screen-toolbar").is_some(),
        "monitor hardware control strip must be mounted immediately while connecting"
    );
    hold_open.store(false, Ordering::Release);
}
