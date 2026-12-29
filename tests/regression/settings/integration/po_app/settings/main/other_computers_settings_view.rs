use super::*;
use super::component_tests::Fixture;
use core::prelude::v1::test;
use std::time::Duration;

#[test]
fn automatic_connection_failure_reports_offline_and_offers_retry() {
    let mut f = Fixture::mount(true);
    let root = tempfile::tempdir().unwrap();
    f.text.0.lock().unwrap().clear();
    f.cx.update(|_, cx| {
        crate::features::flags::open_personal_computers_rollout(cx);
        computers::local_server(cx).update(cx, |link, cx| {
            link.use_dir(root.path().to_owned());
            link.ensure_presence(true, cx);
        });
    });
    let until = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        f.cx.run_until_parked();
        f.draw();
        if f.cx.debug_bounds("sharing-retry").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "no retry after a failed attachment"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(f.said(tr("hosts.settings.reconnectFailure")));
    assert!(!f.said("Online"));
    f.text.0.lock().unwrap().clear();
    f.cx.update(|_, cx| {
        computers::local_server(cx).update(cx, |link, cx| link.ensure_presence(false, cx));
    });
    f.draw();
    assert!(!f.said(tr("hosts.settings.reconnectFailure")));
    assert!(f.cx.debug_bounds("sharing-retry").is_none());
}
