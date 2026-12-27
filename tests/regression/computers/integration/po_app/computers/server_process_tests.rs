//! The engine lives in the Server: a window never runs one outside tests and
//! captures. Compatible builds share the Server.
use super::*;
use core::prelude::v1::test;

#[test]
fn shared_protocol_and_legacy_versions_are_checked_separately() {
    use po_client::server_access::{
        agent_session::{local_socket::LocalWelcome, protocol::AGENT_SESSION_PROTOCOL_VERSION},
        control::SERVER_PROTOCOL,
    };
    let mut hello = LocalWelcome {
        machine_id: None,
        protocol_version: AGENT_SESSION_PROTOCOL_VERSION,
        server_version: "0.6.0".to_owned(),
        server_protocol: None,
    };
    assert!(hello.compatible("0.6.0"));
    assert!(!hello.compatible("0.7.0"));
    hello.server_protocol = Some(SERVER_PROTOCOL);
    assert!(hello.compatible("0.7.0"));
    hello.server_protocol = Some(SERVER_PROTOCOL + 1);
    assert!(!hello.compatible("0.6.0"));
}

#[test]
fn tests_run_the_engine_in_their_own_process() {
    assert!(in_process());
}

/// The production build has no switch back to a window's own engine.
#[test]
fn there_is_no_switch_back_to_a_windows_own_engine() {
    let source = include_str!("../../../../../../desktop/app/src/features/computers/server_process.rs");
    assert!(!source.contains(concat!("PUPPYONE_", "HOST_ENGINE")));
    let chats =
        include_str!("../../../../../../desktop/app/src/features/desktop_agent/workbench/chats.rs");
    assert!(chats.contains("connect_server_window"));
}

/// Two UI releases attach to the same live engine.
#[test]
fn different_builds_share_a_compatible_server() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let mut started = 0;
    let none = connect_at(&data_dir, "0.6.0", || started += 1);
    assert_eq!(none.err().as_deref(), Some(UNAVAILABLE));
    assert_eq!(started, 1);

    let config = puppyone_server::ServerConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        keys: puppyone_server::KeyStorage::Files,
        records: puppyone_server::Records::Local,
        gated: true,
        enrollment: None,
        cli_manifest: None,
    };
    let running = std::thread::spawn(move || puppyone_server::run(&config));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let endpoint = loop {
        if let Ok(endpoint) = connect_at(&data_dir, "0.6.0", || {}) {
            break endpoint;
        }
        assert!(std::time::Instant::now() < deadline, "the Server answers");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(endpoint.server_version, "0.6.0");
    assert!(connect_at(&data_dir, "0.7.0", || started += 1).is_ok());
    assert_eq!(started, 1);

    // The directory shares the same connection policy as chat even before
    // any workspace is open or authorized for remote access.
    let directory = {
        let client = endpoint.agent_client(&data_dir);
        client
            .projects_for_grant(true, vec![])
            .and_then(|(index, _)| {
                client
                    .sync_local_directory(vec![], 0)
                    .map(|changes| (index, changes))
            })
    };
    let dir = po_server_runtime::process::state_dir(&data_dir);
    let app = loop {
        let connected = po_client::server_access::connections::runtime().block_on(
            po_client::server_access::control::connect(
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
    let runtime = po_client::server_access::connections::runtime();
    let agent = runtime
        .block_on(po_client::server_access::agent_session::probe_local_socket_version(&data_dir))
        .unwrap();
    let status = runtime
        .block_on(app.call("status", serde_json::json!({})))
        .unwrap();
    assert_eq!(
        agent.machine_id,
        Some(crate::platform::paths::local_machine_id(&data_dir).unwrap())
    );
    assert_eq!(status["machineId"], serde_json::json!(agent.machine_id));
    assert_ne!(status["machineId"], status["instanceId"]);
    assert!(status["registered"].is_null());
    let _ = po_client::server_access::connections::runtime()
        .block_on(app.call("shutdown", serde_json::json!({})));
    assert_eq!(running.join().unwrap(), 0);
    let (index, changes) = directory.expect("local directory through the running Server");
    assert!(index.has_valid_membership());
    assert!(index.sessions.is_empty());
    assert!(changes.entries.is_empty());
}
