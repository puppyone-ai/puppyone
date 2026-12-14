//! The engine lives in the Host: a window never runs one outside tests and
//! captures, and a Host of another build is replaced.
use super::*;
use core::prelude::v1::test;

#[test]
fn only_a_host_of_this_build_serves_the_apps_windows() {
    assert!(same_build("0.6.0", "0.6.0"));
    assert!(same_build("0.6.0\n", "0.6.0"));
    assert!(!same_build("0.5.9", "0.6.0"));
    assert!(!same_build("", "0.6.0"));
}

#[test]
fn tests_run_the_engine_in_their_own_process() {
    assert!(in_process());
}

/// The production build has no switch back to a window's own engine.
#[test]
fn there_is_no_switch_back_to_a_windows_own_engine() {
    let source = include_str!("../../../../../../desktop/app/src/features/hosts/host_engine.rs");
    assert!(!source.contains(concat!("PUPPYONE_", "HOST_ENGINE")));
    let chats =
        include_str!("../../../../../../desktop/app/src/features/desktop_agent/workbench/chats.rs");
    assert!(chats.contains("connect_host_window"));
}

/// A window reaches only a Host of the App's own build. With none, or
/// another build's, it is told to try again and the App starts (or
/// replaces) the Host.
#[test]
fn a_window_reaches_only_a_host_of_this_build() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let mut started = 0;
    let none = connect_at(&data_dir, "0.6.0", || started += 1);
    assert_eq!(none.err().as_deref(), Some(UNAVAILABLE));
    assert_eq!(started, 1);

    let config = puppyone_host::HostConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        keys: puppyone_host::KeyStorage::Files,
        records: puppyone_host::Records::Local,
        gated: true,
        enrollment: None,
        cli_manifest: None,
    };
    let running = std::thread::spawn(move || puppyone_host::run(&config));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let endpoint = loop {
        if let Ok(endpoint) = connect_at(&data_dir, "0.6.0", || {}) {
            break endpoint;
        }
        assert!(std::time::Instant::now() < deadline, "the Host answers");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(endpoint.host_version, "0.6.0");
    assert!(connect_at(&data_dir, "0.7.0", || started += 1).is_err());
    assert_eq!(started, 2);

    let dir = crate::workspace::hosts::process::state_dir(&data_dir);
    let app = loop {
        let connected = crate::workspace::hosts::remote::runtime().block_on(
            crate::workspace::hosts::control::connect(
                &dir,
                "desktop",
                std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
                std::sync::Arc::new(|_, _| {}),
                || {},
            ),
        );
        if let Ok(app) = connected {
            break app;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the control channel opens"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let _ = crate::workspace::hosts::remote::runtime()
        .block_on(app.call("shutdown", serde_json::json!({})));
    assert_eq!(running.join().unwrap(), 0);
}
