use super::*;
use crate::host::testing::{API, DEVICE, Relay, gateways, provision};
use crate::workspace::hosts::control;
use crate::workspace::hosts::process::state_dir;
use crate::workspace::hosts::remote::runtime;
use po_client::features::session_ports::local::HostConnection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Asks the Host serving `data_dir` to shut down over its control channel
/// (as the desktop app does), once that channel is open.
fn shut_down(data_dir: &Path) {
    let dir = state_dir(data_dir);
    let mut app = None;
    wait_until("the control channel opens", || {
        app = runtime().block_on(control::connect(
            &dir,
            "desktop",
            Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
            Arc::new(|_, _| {}),
            || {},
        ))
        .ok();
        app.is_some()
    });
    let app = app.unwrap();
    let _ = runtime().block_on(app.call("shutdown", json!({})));
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A headless Host on a provisioned cloud computer: it reads its command
/// line, serves the Host protocol to this computer's clients from its own
/// engine, resumes its device connection to the relay with the key it keeps
/// in a file (no keychain, no window, no release gate), and stops when its
/// control channel says so, removing its endpoints.
#[test]
fn a_headless_host_serves_its_engine_and_reaches_the_relay() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision(&data_dir, &workspace);

    let config = HostConfig::from_args(
        [
            "--headless".to_string(),
            "--data-dir".to_string(),
            data_dir.to_string_lossy().into_owned(),
            "--deployment".to_string(),
            API.to_string(),
        ],
        |_| None,
        || PathBuf::from("/unused"),
        "0.6.0",
    )
    .unwrap();
    let relay = Relay::default();
    let seams = Seams {
        gateways: Some(gateways(&relay)),
    };
    let running = std::thread::spawn(move || run_with(&config, seams));

    // This computer's clients reach the Host's engine.
    let mut connection = None;
    wait_until("the Host socket answers", || {
        connection = HostConnection::connect(&data_dir, "headless-test").ok();
        connection.is_some()
    });
    let connection = connection.unwrap();
    assert_eq!(connection.welcome().host_version, "0.6.0");

    // The device connection resumed on its own and reached the relay.
    wait_until("the relay is asked for a challenge", || {
        relay.0.lock().unwrap().iter().any(|device| device == DEVICE)
    });

    // The control channel stops it.
    connection.close();
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
    let paths = crate::agent::contract::host_protocol::local_host_paths(&data_dir);
    assert!(!paths.token.exists(), "the Host's token is removed");
    assert!(HostConnection::connect(&data_dir, "late").is_err());
}

/// A second Host for the same data directory finds the first and leaves
/// without starting a second engine's endpoint.
#[test]
fn a_second_host_for_the_same_data_leaves_at_once() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = HostConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        keys: KeyStorage::Files,
        records: super::super::config::Records::Local,
        gated: false,
        enrollment: None,
    };
    let first_config = config.clone();
    let first = std::thread::spawn(move || {
        run_with(
            &first_config,
            Seams {
                gateways: Some(gateways(&Relay::default())),
            },
        )
    });
    wait_until("the first Host answers", || {
        HostConnection::connect(&data_dir, "probe").is_ok()
    });
    let token = std::fs::read_to_string(
        crate::agent::contract::host_protocol::local_host_paths(&data_dir).token,
    )
    .unwrap();
    assert_eq!(run_with(&config, Seams::default()), 0);
    assert_eq!(
        std::fs::read_to_string(
            crate::agent::contract::host_protocol::local_host_paths(&data_dir).token
        )
        .unwrap(),
        token,
        "the first Host's token stays"
    );
    shut_down(&data_dir);
    assert_eq!(first.join().unwrap(), 0);
}

/// A Host told to keep its records in the Cloud but never provisioned as a
/// device of that Cloud stops before it starts an engine: it could not sign
/// a single record.
#[test]
fn a_host_that_cannot_reach_its_cloud_records_does_not_start() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = HostConfig::from_args(
        [
            "--headless".to_string(),
            "--data-dir".to_string(),
            data_dir.to_string_lossy().into_owned(),
            "--deployment".to_string(),
            API.to_string(),
            "--records".to_string(),
            "cloud".to_string(),
        ],
        |_| None,
        || PathBuf::from("/unused"),
        "0.6.0",
    )
    .unwrap();
    assert_eq!(run_with(&config, Seams::default()), 1);
    assert!(HostConnection::connect(&data_dir, "late").is_err());
}

/// The desktop's Host (gated) runs this computer's Agents whether or not
/// this build shares folders: its engine answers this computer's windows,
/// and outside the rollout it refuses every sharing method and never
/// connects to the relay. It stops when the App asks.
#[test]
fn the_desktops_host_runs_its_engine_whether_or_not_it_shares() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = HostConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        // The keychain is the desktop's; a test keeps keys in files.
        keys: crate::host::config::KeyStorage::Files,
        records: crate::host::config::Records::Local,
        gated: true,
        enrollment: None,
    };
    let relay = Relay::default();
    let seams = Seams {
        gateways: Some(gateways(&relay)),
    };
    let running = std::thread::spawn(move || run_with(&config, seams));

    let mut connection = None;
    wait_until("the Host socket answers", || {
        connection = HostConnection::connect(&data_dir, "desktop-test").ok();
        connection.is_some()
    });
    assert_eq!(connection.as_ref().unwrap().welcome().host_version, "0.6.0");

    let dir = state_dir(&data_dir);
    let mut app = None;
    wait_until("the control channel opens", || {
        app = runtime()
            .block_on(control::connect(
                &dir,
                "desktop",
                Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                Arc::new(|_, _| {}),
                || {},
            ))
            .ok();
        app.is_some()
    });
    let app = app.unwrap();
    let registered = runtime().block_on(app.call("identityRegister", json!({"name": "Mac"})));
    if !crate::workspace::hosts::AVAILABLE {
        assert_eq!(
            registered,
            Err(crate::workspace::hosts::service::SHARING_UNAVAILABLE.to_owned())
        );
        assert!(relay.0.lock().unwrap().is_empty(), "never reaches the relay");
    }
    connection.unwrap().close();
    let _ = runtime().block_on(app.call("shutdown", json!({})));
    assert_eq!(running.join().unwrap(), 0);
}
