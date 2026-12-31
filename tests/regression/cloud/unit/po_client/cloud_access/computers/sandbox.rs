use super::*;
use crate::cloud_access::account::{
    ScreenSocket, ServiceCode, responding_account_fixture, responding_screen_account_fixture,
};
use serde_json::json;

#[test]
fn exhausted_runtime_does_not_revoke_a_paid_screen_seat() {
    for status in [402, 503] {
        for code in ["runtime_credit_insufficient", "workbench_hours_exhausted"] {
            let error = auth::Error::Response(status, Some(code), Default::default());
            assert_eq!(map_sandbox_error(error), SandboxError::HoursExhausted);
            assert_eq!(map_connect_error(error), ScreenConnectError::HoursExhausted);
        }
    }
    assert_eq!(
        map_connect_error(auth::Error::Http(402)),
        ScreenConnectError::PlanRequired
    );
    assert_eq!(
        map_connect_error(auth::Error::Http(503)),
        ScreenConnectError::Failed
    );
}

#[test]
fn read_sandbox_tolerates_missing_and_malformed_fields() {
    assert_eq!(read_sandbox(&Value::Null), CloudSandbox::default());
    assert_eq!(read_sandbox(&json!("nope")), CloudSandbox::default());

    let parsed = read_sandbox(&json!({
        "profile": 42,
        "next_profile": "desktop",
        "settings": { "desktop": "yes", "screen_stream": false },
        "features": [
            null,
            { "id": 1, "enabled": true },
            { "id": "unknown_future", "enabled": true },
            {
                "id": "screen_stream",
                "installed": true,
                "enabled": true,
                "preview": false,
                "transport": "vnc",
                "requires": ["desktop", 99]
            }
        ]
    }));
    assert_eq!(parsed.profile, None);
    assert_eq!(parsed.next_profile.as_deref(), Some("desktop"));
    assert_eq!(parsed.settings.desktop, None);
    assert_eq!(parsed.settings.screen_stream, Some(false));
    assert_eq!(parsed.features.len(), 2);
    assert_eq!(
        parsed.contributions(Some(SandboxSlot::SidebarFooter)),
        vec![SCREEN_STREAM_FEATURE]
    );
    assert_eq!(
        parsed.availability(),
        ScreenAvailability::Stream {
            transport: "vnc".into()
        }
    );
}

#[test]
fn availability_covers_preview_install_stream_off_and_unavailable() {
    let preview = read_sandbox(&json!({
        "features": [{ "id": "screen_stream", "installed": true, "enabled": true, "preview": true, "transport": "vnc" }]
    }));
    assert_eq!(preview.availability(), ScreenAvailability::Preview);

    assert_eq!(
        CloudSandbox::default().availability(),
        ScreenAvailability::Install { pending: false }
    );

    let pending = read_sandbox(&json!({
        "profile": "headless",
        "next_profile": "desktop",
        "features": [{ "id": "screen_stream", "installed": false, "enabled": false, "reason": "not_installed" }]
    }));
    assert_eq!(
        pending.availability(),
        ScreenAvailability::Install { pending: true }
    );
    assert!(pending.desktop_pending());

    let requires_uninstalled = read_sandbox(&json!({
        "features": [{ "id": "screen_stream", "installed": false, "enabled": false, "reason": "requires" }]
    }));
    assert_eq!(
        requires_uninstalled.availability(),
        ScreenAvailability::Install { pending: false }
    );

    let stream_off = read_sandbox(&json!({
        "features": [{ "id": "screen_stream", "installed": true, "enabled": false, "reason": "user_disabled", "transport": "vnc" }]
    }));
    assert_eq!(stream_off.availability(), ScreenAvailability::StreamOff);

    let unsupported_transport = read_sandbox(&json!({
        "features": [{ "id": "screen_stream", "installed": true, "enabled": true, "transport": "rdp" }]
    }));
    assert_eq!(
        unsupported_transport.availability(),
        ScreenAvailability::Unavailable
    );

    // Only a computer that has a screen (or a preview of one) offers it.
    assert!(preview.screen_present());
    assert!(stream_off.screen_present());
    assert!(unsupported_transport.screen_present());
    assert!(!CloudSandbox::default().screen_present());
    assert!(!pending.screen_present());
    assert!(!requires_uninstalled.screen_present());
}

/// `cloudSandboxFeatures`: a disabled screen contributes nothing; a
/// computer staying on its own profile offers to install a desktop now;
/// the owner's toggle reads as off while any other refusal reads as
/// unavailable.
#[test]
fn disabled_screens_contribute_nothing_and_refusals_are_told_apart() {
    let screen = |extra: Value| {
        let mut feature = json!({
            "id": "screen_stream", "surface": "screen", "transport": "vnc",
            "installed": true, "enabled": true, "reason": null, "preview": false
        });
        feature
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        read_sandbox(&json!({
            "profile": "desktop", "next_profile": "desktop", "settings": {},
            "features": [{"id": "desktop", "installed": true, "enabled": true}, feature,
                         {"id": "browser", "installed": true, "enabled": true},
                         {"id": "from_a_newer_server", "surface": "panel", "installed": true, "enabled": true}]
        }))
    };
    assert_eq!(
        screen(json!({})).contributions(Some(SandboxSlot::SidebarFooter)),
        vec![SCREEN_STREAM_FEATURE]
    );
    let off = screen(json!({"enabled": false, "reason": "user_disabled"}));
    assert!(
        off.contributions(Some(SandboxSlot::SidebarFooter))
            .is_empty()
    );
    assert_eq!(off.availability(), ScreenAvailability::StreamOff);
    assert_eq!(
        screen(json!({"enabled": false, "reason": "disabled"})).availability(),
        ScreenAvailability::Unavailable
    );
    let base = read_sandbox(&json!({
        "profile": "base", "next_profile": "base",
        "features": [{"id": "screen_stream", "installed": false, "enabled": false, "reason": "not_installed"}]
    }));
    assert_eq!(
        base.availability(),
        ScreenAvailability::Install { pending: false }
    );
}

#[test]
fn settings_body_sends_the_operating_system_chosen_at_creation() {
    assert_eq!(
        settings_body(&SandboxSettings {
            platform: Some("windows"),
            ..Default::default()
        }),
        Some(serde_json::json!({"platform": "windows"}))
    );
}

#[test]
fn settings_body_sends_only_the_settings_given() {
    assert_eq!(settings_body(&SandboxSettings::default()), None);
    assert_eq!(
        settings_body(&SandboxSettings {
            desktop: Some(true),
            ..Default::default()
        }),
        Some(json!({ "desktop": true }))
    );
    assert_eq!(
        settings_body(&SandboxSettings {
            desktop: Some(false),
            screen_stream: Some(true),
            ..Default::default()
        }),
        Some(json!({ "desktop": false, "screen_stream": true }))
    );
    assert_eq!(
        settings_body(&SandboxSettings {
            isolated_agent_sandboxes: Some(true),
            ..Default::default()
        }),
        Some(json!({ "isolated_agent_sandboxes": true }))
    );
    let parsed = read_sandbox(&json!({
        "profile": "base",
        "next_profile": "base",
        "settings": { "isolated_agent_sandboxes": true },
        "features": []
    }));
    assert!(parsed.isolated_agent_sandboxes_enabled());
}

#[test]
fn connect_screen_maps_409_to_asleep_and_opens_ticketed_stream() {
    let (asleep_broker, _) = responding_account_fixture(Arc::new(|req| {
        assert_eq!(req.path, "/projects/proj-1/workbench/screen/session");
        Err(auth::Error::Service(409, ServiceCode::NotRunning))
    }));
    let binding = asleep_broker.signed_in_binding().unwrap();
    let cancel = Cancellation::default();
    let target = SandboxTarget {
        broker: asleep_broker,
        binding,
        project: "proj-1".into(),
        storage: "puppyone-cloud://test/".into(),
        sandbox: Arc::new(Mutex::new(CloudSandbox::default())),
    };
    assert_eq!(
        target.connect_screen(true, &cancel).err(),
        Some(ScreenConnectError::Asleep)
    );

    let (live_broker, _) = responding_screen_account_fixture(
        Arc::new(|req| match (req.method.as_str(), req.path.as_str()) {
            ("PUT", "/projects/proj-1/workbench/sandbox") => Ok(json!({
                "profile": "headless",
                "next_profile": "desktop",
                "settings": { "desktop": true, "screen_stream": true },
                "features": [{ "id": "screen_stream", "installed": false, "enabled": false, "reason": "not_installed" }]
            })),
            ("POST", "/projects/proj-1/workbench/screen/session") => Ok(json!({
                "ticket": "tok-123",
                "protocol": "puppyone.screen.v1",
                "ticket_protocol_prefix": "puppyone.screen.ticket.",
                "transport": "vnc",
                "expires_at": "2026-11-15T12:00:00Z"
            })),
            _ => Err(auth::Error::Http(404)),
        }),
        Arc::new(|url, protocols| {
            assert_eq!(
                url.as_str(),
                "ws://127.0.0.1:18080/api/v1/projects/proj-1/workbench/screen/stream"
            );
            assert_eq!(protocols.0, "puppyone.screen.v1");
            assert_eq!(protocols.1, "puppyone.screen.ticket.tok-123");
            let (client, server) = ScreenSocket::pair();
            std::thread::spawn(move || {
                futures_lite_send(server, b"RFB 003.008\n".to_vec());
            });
            Ok(client)
        }),
    );
    let live_binding = live_broker.signed_in_binding().unwrap();
    let live_target = SandboxTarget {
        broker: live_broker,
        binding: live_binding,
        project: "proj-1".into(),
        storage: "puppyone-cloud://test/".into(),
        sandbox: Arc::new(Mutex::new(CloudSandbox::default())),
    };
    let updated = live_target
        .update(
            SandboxSettings {
                desktop: Some(true),
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    assert_eq!(
        updated.availability(),
        ScreenAvailability::Install { pending: true }
    );
    let (ConnectedScreen::Vnc(socket), CloudScreenPlan::Rfb) =
        live_target.connect_screen(true, &cancel).unwrap()
    else {
        panic!("legacy Cloud Computers use RFB")
    };
    let greeting = poll_recv(&socket).unwrap();
    assert_eq!(greeting, b"RFB 003.008\n");
}

fn futures_lite_send(socket: ScreenSocket, bytes: Vec<u8>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(socket.send(bytes)).unwrap();
}

fn poll_recv(socket: &ScreenSocket) -> Option<Vec<u8>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(socket.recv())
}

#[test]
fn signaling_failure_redeems_a_fresh_ticket_only_on_transport_failure_and_an_rfb_offer() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    for (failure, fallback_allowed, expected) in [
        (auth::Error::Unavailable, true, 2),
        (auth::Error::Unavailable, false, 1),
        (auth::Error::Http(403), true, 1),
        (auth::Error::InvalidCredentials, true, 1),
        (auth::Error::SessionChanged, true, 1),
    ] {
        let issued = Arc::new(AtomicUsize::new(0));
        let count = issued.clone();
        let (broker, _events) = responding_screen_account_fixture(
            Arc::new(move |req| {
                assert_eq!(req.path, "/projects/proj-1/workbench/screen/session");
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(json!({
                    "ticket": format!("single-use-{n}"),
                    "protocol": "puppyone.screen.v1",
                    "ticket_protocol_prefix": "puppyone.screen.ticket.",
                    "transport": "vnc",
                    "transports": if fallback_allowed {vec!["webrtc", "vnc"]} else {vec!["webrtc"]},
                    "signal_protocol": "puppyone.screen.signal.v1",
                    "ice_servers": [{"urls": "turn:relay.example.test"}]
                }))
            }),
            Arc::new(move |url, protocols| {
                if url.path().ends_with("/signal") {
                    assert_eq!(protocols.1, "puppyone.screen.ticket.single-use-1");
                    return Err(failure);
                }
                assert!(url.path().ends_with("/stream"));
                assert_eq!(protocols.1, "puppyone.screen.ticket.single-use-2");
                Ok(ScreenSocket::pair().0)
            }),
        );
        let target = SandboxTarget {
            binding: broker.signed_in_binding().unwrap(),
            broker,
            project: "proj-1".into(),
            storage: "puppyone-cloud://test/".into(),
            sandbox: Arc::new(Mutex::new(CloudSandbox::default())),
        };
        use crate::application::screen::{ScreenPort, ScreenTarget};
        let result = ScreenTarget::cloud(target).connect(true, &Cancellation::default());
        assert_eq!(
            issued.load(Ordering::SeqCst),
            expected,
            "{failure:?} allowed={fallback_allowed}"
        );
        assert_eq!(result.is_ok(), expected == 2);
        if let Ok(session) = result {
            assert!(matches!(session.transport, ConnectedScreen::Vnc(_)));
        }
    }
}

#[test]
fn video_only_cloud_computers_are_available_to_native_decoders() {
    let sandbox = read_sandbox(&json!({
        "profile": "desktop",
        "features": [{ "id": "screen_stream", "installed": true, "enabled": true, "transport": "webrtc" }]
    }));
    assert_eq!(
        sandbox.availability(),
        ScreenAvailability::Stream {
            transport: "webrtc".to_owned()
        }
    );
}

#[test]
fn only_explicit_not_running_is_sleep_evidence() {
    assert_eq!(map_connect_error(auth::Error::Http(409)), ScreenConnectError::Failed);
    assert_eq!(
        map_connect_error(auth::Error::Response(409, Some("workbench_busy"), Default::default())),
        ScreenConnectError::Failed
    );
    assert_eq!(
        map_connect_error(auth::Error::Response(409, Some("workbench_not_running"), Default::default())),
        ScreenConnectError::Asleep
    );
}
