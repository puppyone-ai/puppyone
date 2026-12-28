use super::*;
use serde_json::json;

const API: &str = "https://qubits-api.puppyone.ai";

#[test]
fn only_a_missing_bundled_endpoint_can_select_legacy_defaults() {
    for base in [API, "https://api.puppyone.ai/api/v1"] {
        let deployment = Deployment::discover(base, 404, &Value::Null).unwrap();
        assert_eq!(deployment.source, Source::Legacy);
        assert_eq!(deployment.directories, ComputerDirectories::Both);
        for status in [200, 201, 204, 302, 429, 500, 503] {
            assert!(Deployment::discover(base, status, &Value::Null).is_none());
        }
    }
    for base in [
        "https://api.puppyone.ai.other.test",
        "http://api.puppyone.ai",
        "https://api.puppyone.ai:8443",
        "https://qubits-api.puppyone.ai/tenant",
        "https://api.local",
    ] {
        assert!(Deployment::discover(base, 404, &Value::Null).is_none());
    }
}

#[test]
fn published_flags_are_independent_and_survive_projection() {
    for (personal, cloud, expected) in [
        (false, false, ComputerDirectories::Disabled),
        (true, false, ComputerDirectories::Personal),
        (false, true, ComputerDirectories::Cloud),
        (true, true, ComputerDirectories::Both),
    ] {
        let doc = json!({"schemaVersion":1,"source":"legacy","directories":"both",
            "capabilities":{"personalComputers":personal,"cloudComputers":cloud,
            "billing":false,"inference":"native","screenRelay":false,"secret":"not public"}});
        let deployment = Deployment::discover(API, 200, &doc).unwrap();
        let public = serde_json::to_value(deployment).unwrap();
        assert!(public["capabilities"].get("secret").is_none());
        let snapshot = Deployment::read_snapshot(&public).unwrap();
        assert_eq!(snapshot.source, Source::Published);
        assert_eq!(snapshot.directories, expected);
        assert_eq!(snapshot.directories.personal(), personal);
        assert_eq!(snapshot.directories.cloud(), cloud);
        assert_eq!(snapshot.capabilities.cloud_screen, cloud);
        assert_eq!(snapshot.capabilities.isolated_agents, cloud);
        assert!(Deployment::read_snapshot(&doc).is_none());
    }
}

#[test]
fn denial_withdraws_features_and_only_a_new_publication_reopens_them() {
    let published = Deployment::new(Source::Published, DeploymentCapabilities::LEGACY);
    let legacy = Deployment::discover(API, 404, &Value::Null).unwrap();
    for status in [401, 403, 410] {
        let denied = Deployment::reconcile(
            Some(published),
            Deployment::discover(API, status, &Value::Null),
        )
        .unwrap();
        assert_eq!(denied.source, Source::Denied);
        assert_eq!(denied.capabilities, DeploymentCapabilities::LOCAL);
        assert_eq!(denied.directories, ComputerDirectories::Disabled);
        assert_eq!(Deployment::read_snapshot(&json!(denied)), Some(denied));
        assert!(Deployment::reconcile(Some(denied), Some(legacy)).is_none());
        assert_eq!(
            Deployment::reconcile(Some(denied), Some(published)),
            Some(published)
        );
    }
    let mut claimed = json!(legacy);
    claimed["source"] = json!("denied");
    assert!(Deployment::read_snapshot(&claimed).is_none());
    assert!(Deployment::reconcile(Some(published), Some(legacy)).is_none());
    assert!(Deployment::reconcile(Some(published), None).is_none());
    assert!(Deployment::reconcile(None, Some(legacy)).is_some());
    assert_eq!(legacy.refresh_after_ms, 60_000);
    assert_eq!(published.refresh_after_ms, 300_000);
    assert_eq!(
        (0..7).map(retry_after_ms).collect::<Vec<_>>(),
        [0, 5000, 15000, 30000, 60000, 120000, 120000]
    );
    assert_eq!(retry_after_ms(u32::MAX), 120_000);
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::test(start_paused = true)]
async fn native_monitor_recovers_keeps_restrictions_and_stops_on_sign_out() {
    use crate::cloud_access::account::account_fixture;
    use std::time::Duration;
    use tokio::sync::watch;

    let (broker, _browser) = account_fixture();
    let (wake, requested) = watch::channel(());
    let (publish, mut events) = watch::channel((None, DeploymentStatus::default()));
    let (notify, mut calls) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(native::follow(
        broker.subscribe(),
        requested,
        publish,
        move |_| {
            let (send, receive) = tokio::sync::oneshot::channel();
            notify.send(send).unwrap();
            async move { receive.await.ok().flatten() }
        },
    ));
    let published = Deployment::new(Source::Published, DeploymentCapabilities::LEGACY);
    let denied = Deployment::discover(API, 403, &Value::Null);
    let legacy = Deployment::discover(API, 404, &Value::Null);
    for (reply, expected, stale, delay) in [
        (None, None, true, 5),
        (None, None, true, 15),
        (None, None, true, 30),
        (None, None, true, 60),
        (None, None, true, 120),
        (None, None, true, 120),
        (legacy, legacy, false, 60),
        (Some(published), Some(published), false, 300),
        (None, Some(published), true, 5),
        (denied, denied, false, 60),
        (legacy, denied, true, 5),
        (None, denied, true, 15),
        (Some(published), Some(published), false, 300),
    ] {
        let response = calls.recv().await.unwrap();
        response.send(reply).unwrap();
        events.changed().await.unwrap();
        assert_eq!(
            events.borrow_and_update().1,
            DeploymentStatus {
                snapshot: expected,
                stale
            }
        );
        tokio::time::advance(Duration::from_millis(delay * 1000 - 1)).await;
        tokio::task::yield_now().await;
        assert!(calls.try_recv().is_err());
        tokio::time::advance(Duration::from_millis(1)).await;
    }
    let in_flight = calls.recv().await.unwrap();
    broker.sign_out();
    events.changed().await.unwrap();
    assert_eq!(*events.borrow(), (None, DeploymentStatus::default()));
    assert!(in_flight.send(legacy).is_err());
    wake.send(()).unwrap();
    tokio::time::advance(Duration::from_secs(600)).await;
    tokio::task::yield_now().await;
    assert!(calls.try_recv().is_err());
    drop(wake);
    task.await.unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn setup_precedes_login_but_access_waits_for_an_offer() {
    let pending = DeploymentStatus::default();
    assert!(pending.pending() && pending.cloud_setup_visible(false));
    assert!(!pending.cloud_setup_visible(true));
    assert_eq!(pending.capabilities(), DeploymentCapabilities::LOCAL);
    for status in [
        DeploymentStatus {
            stale: true,
            ..pending
        },
        DeploymentStatus {
            snapshot: Deployment::discover(API, 403, &Value::Null),
            ..pending
        },
        DeploymentStatus {
            snapshot: Some(Deployment::new(
                Source::Published,
                DeploymentCapabilities::LOCAL,
            )),
            ..pending
        },
    ] {
        assert!(!status.pending());
        assert!(!status.cloud_setup_visible(false));
        assert!(!status.cloud_setup_visible(true));
    }
}
