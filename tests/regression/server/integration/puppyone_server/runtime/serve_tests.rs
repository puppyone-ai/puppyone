use super::*;
use crate::runtime::testing::{API, DEVICE, Relay, gateways, provision};
use po_client::server_access::agent_session::{local_socket_paths, probe_local_socket_version};
use po_client::server_access::control;
use po_server_runtime::process::state_dir;
use po_client::server_access::connections::runtime;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Asks the Server serving `data_dir` to shut down over its control channel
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

/// A headless Server on a provisioned cloud computer: it reads its command
/// line, serves the Server protocol to this computer's clients from its own
/// engine, resumes its device connection to the relay with the key it keeps
/// in a file (no keychain, no window, no release gate), and stops when its
/// control channel says so, removing its endpoints.
#[test]
fn a_headless_server_serves_its_engine_and_reaches_the_relay() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision(&data_dir, &workspace);

    let config = ServerConfig::from_args(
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
        ..Seams::default()
    };
    let running = std::thread::spawn(move || run_with(&config, seams));

    // This computer's clients reach the Server's engine over Channel 1 local socket.
    let mut welcome = None;
    wait_until("the Server Channel 1 socket answers", || {
        welcome = runtime()
            .block_on(probe_local_socket_version(&data_dir))
            .ok();
        welcome.is_some()
    });
    assert_eq!(welcome.unwrap().server_version, "0.6.0");

    // The device connection resumed on its own and reached the relay.
    wait_until("the relay is asked for a challenge", || {
        relay.0.lock().unwrap().iter().any(|device| device == DEVICE)
    });

    // The control channel stops it.
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
    let (_, token_path) = local_socket_paths(&data_dir);
    assert!(!token_path.exists(), "the Server's token is removed");
    assert!(
        runtime()
            .block_on(probe_local_socket_version(&data_dir))
            .is_err()
    );
}

/// A second Server for the same data directory finds the first and leaves
/// without starting a second engine's endpoint.
#[test]
fn a_second_server_for_the_same_data_leaves_at_once() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = ServerConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        keys: KeyStorage::Files,
        records: crate::runtime::config::Records::Local,
        gated: false,
        enrollment: None,
        cli_manifest: None,
    };
    let first_config = config.clone();
    let first = std::thread::spawn(move || {
        run_with(
            &first_config,
            Seams {
                gateways: Some(gateways(&Relay::default())),
                ..Seams::default()
            },
        )
    });
    wait_until("the first Server answers", || {
        runtime()
            .block_on(probe_local_socket_version(&data_dir))
            .is_ok()
    });
    let (_, token_path) = local_socket_paths(&data_dir);
    let token = std::fs::read_to_string(&token_path).unwrap();
    assert_eq!(run_with(&config, Seams::default()), 0);
    assert_eq!(
        std::fs::read_to_string(&token_path).unwrap(),
        token,
        "the first Server's token stays"
    );
    shut_down(&data_dir);
    assert_eq!(first.join().unwrap(), 0);
}

/// A Server told to keep its records in the Cloud but never provisioned as a
/// device of that Cloud stops before it starts an engine: it could not sign
/// a single record.
#[test]
fn a_server_that_cannot_reach_its_cloud_records_does_not_start() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = ServerConfig::from_args(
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
    assert!(runtime().block_on(probe_local_socket_version(&data_dir)).is_err());
}

/// The desktop's Server (gated) runs this computer's Agents whether or not
/// this build shares folders: its engine answers this computer's windows,
/// and outside the rollout it refuses every sharing method and never
/// connects to the relay. It stops when the App asks.
#[test]
fn the_desktops_server_runs_its_engine_whether_or_not_it_shares() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let config = ServerConfig {
        data_dir: data_dir.clone(),
        version: "0.6.0".into(),
        deployment: None,
        // The keychain is the desktop's; a test keeps keys in files.
        keys: crate::runtime::config::KeyStorage::Files,
        records: crate::runtime::config::Records::Local,
        gated: true,
        enrollment: None,
        cli_manifest: None,
    };
    let relay = Relay::default();
    let seams = Seams {
        gateways: Some(gateways(&relay)),
        ..Seams::default()
    };
    let running = std::thread::spawn(move || run_with(&config, seams));

    let mut welcome = None;
    wait_until("the Server Channel 1 socket answers", || {
        welcome = runtime()
            .block_on(probe_local_socket_version(&data_dir))
            .ok();
        welcome.is_some()
    });
    assert_eq!(welcome.unwrap().server_version, "0.6.0");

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
    if !po_client::server_access::AVAILABLE {
        assert_eq!(
            registered,
            Err(po_server_runtime::service::SHARING_UNAVAILABLE.to_owned())
        );
        assert!(relay.0.lock().unwrap().is_empty(), "never reaches the relay");
    }
    let _ = runtime().block_on(app.call("shutdown", json!({})));
    assert_eq!(running.join().unwrap(), 0);
}

/// `npm` for a Server under test: packs the one pinned codex tarball and
/// records each install.
struct PinnedNpm {
    tarball: Vec<u8>,
    installs: std::sync::Mutex<usize>,
}

impl crate::runtime::steward::Runner for PinnedNpm {
    fn run(&self, command: &[String]) -> Result<String, String> {
        match command.get(1).map(String::as_str) {
            Some("pack") if command[2] == "@openai/codex@0.174.0" => {
                let staging = PathBuf::from(&command[4]);
                std::fs::write(staging.join("codex.tgz"), &self.tarball)
                    .map_err(|e| e.to_string())?;
                Ok("codex.tgz\n".into())
            }
            Some("install") => {
                *self.installs.lock().unwrap() += 1;
                Ok(String::new())
            }
            _ => Err(format!("unexpected {command:?}")),
        }
    }
}

/// A cloud computer's Server installs the Agent CLIs the Cloud pins as soon
/// as it starts, under the Agent user's home where every product looks for
/// them, while it already serves this computer; started again it finds
/// them installed and installs nothing.
#[test]
fn a_cloud_computers_server_installs_the_pinned_clis_when_it_starts() {
    use base64::Engine as _;
    use sha2::Digest as _;
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let home = data_dir.join("home");
    let manifest = data_dir.join("catalog.json");
    let tarball = b"the real codex".to_vec();
    std::fs::write(
        &manifest,
        format!(
            r#"{{"schemaVersion": 1, "agents": {{"codex": {{"package": "@openai/codex",
                "version": "0.174.0", "binary": "codex", "integrity": "sha512-{}"}}}}}}"#,
            base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(&tarball))
        ),
    )
    .unwrap();
    let config = ServerConfig::from_args(
        [
            "--headless".to_string(),
            "--data-dir".to_string(),
            data_dir.to_string_lossy().into_owned(),
            "--cli-manifest".to_string(),
            manifest.to_string_lossy().into_owned(),
        ],
        |_| None,
        || PathBuf::from("/unused"),
        "0.6.0",
    )
    .unwrap();
    let npm = Arc::new(PinnedNpm {
        tarball,
        installs: Default::default(),
    });
    let layout = crate::runtime::steward::InstallLayout::under_home(&home);
    for start in 0..2 {
        let seams = Seams {
            steward: Some((layout.clone(), npm.clone())),
            ..Seams::default()
        };
        let running = {
            let config = config.clone();
            std::thread::spawn(move || run_with(&config, seams))
        };
        wait_until("the Server Channel 1 socket answers", || {
            runtime()
                .block_on(probe_local_socket_version(&data_dir))
                .is_ok()
        });
        wait_until("the pinned codex is installed", || {
            crate::runtime::steward::installed_version(&layout, "codex").as_deref() == Some("0.174.0")
        });
        // The steward has finished once it has nothing left to install.
        std::thread::sleep(Duration::from_millis(200));
        shut_down(&data_dir);
        assert_eq!(running.join().unwrap(), 0);
        assert_eq!(*npm.installs.lock().unwrap(), 1, "start {start}");
    }
}

#[test]
fn personal_desktop_and_cloud_owner_use_native_turns_but_headless_guests_do_not() {
    assert_eq!(
        authority(&Records::Local, true),
        AgentAuthority::PersonalOwner
    );
    assert_eq!(
        remote_turns(authority(&Records::Local, true)),
        RemoteTurns::PersonalOwner
    );
    assert_eq!(
        remote_turns(authority(&Records::Cloud, false)),
        RemoteTurns::Owner
    );
    assert_eq!(
        remote_turns(authority(&Records::Local, false)),
        RemoteTurns::Guest
    );
}
