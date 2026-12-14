use super::*;
use core::prelude::v1::test;
use fixture as snapshot;

#[test]
fn the_switch_and_the_disclosure_read_the_product_state() {
    let mut t = Telemetry::default();
    // Before the first read: on, and no disclosure.
    assert!(t.analytics_checked() && !t.disclosure_required());
    // A Stable build that has not shown the notice: off until shown.
    t.snapshot = Some(snapshot(Level::Basic, true, true));
    assert!(!t.analytics_checked() && t.disclosure_required());
    // A development build: on, never asks.
    t.snapshot = Some(snapshot(Level::Basic, false, false));
    assert!(t.analytics_checked() && !t.disclosure_required());
    t.snapshot = Some(snapshot(Level::Off, true, false));
    assert!(!t.analytics_checked() && !t.disclosure_required());
    assert!(!t.can_change());
}

#[gpui::test]
fn a_level_change_and_the_disclosure_go_through_the_service(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let service = Service::new(
        Config {
            root: dir.path().to_path_buf(),
            identity: build_identity::Identity {
                channel: build_identity::Channel::Stable,
                version: "0.4.0".into(),
                packaged: true,
                ..build_identity::current()
            },
            platform: "darwin".into(),
            architecture: "arm64".into(),
            os_major: "15".into(),
            transport: None,
        },
        Deps {
            timers: false,
            ..Deps::default()
        },
    );
    let first = service.start().unwrap();
    let entity = cx.update(|cx| {
        let entity = cx.new(|_| Telemetry {
            service: Some(service.clone()),
            snapshot: Some(first),
            ..Telemetry::default()
        });
        cx.set_global(Handle(entity.clone()));
        entity
    });
    cx.read(|cx| assert!(entity.read(cx).disclosure_required()));
    entity.update(cx, |t, cx| t.disclosure_presented(cx));
    cx.run_until_parked();
    cx.read(|cx| {
        let t = entity.read(cx);
        // Seen now: no other Homepage asks again.
        assert!(!t.disclosure_required());
        assert_eq!(t.snapshot.as_ref().unwrap().notice_seen_version, 2);
    });
    entity.update(cx, |t, cx| t.set_analytics(false, cx));
    cx.read(|cx| assert!(entity.read(cx).saving));
    cx.run_until_parked();
    cx.read(|cx| {
        let t = entity.read(cx);
        assert!(!t.saving && !t.error && !t.analytics_checked());
    });
    assert_eq!(service.snapshot().unwrap().level, Level::Off);
    cx.update(note_foreground);
    cx.run_until_parked();
    entity.update(cx, |t, cx| t.set_analytics(true, cx));
    cx.run_until_parked();
    cx.read(|cx| assert!(entity.read(cx).analytics_checked()));
}
