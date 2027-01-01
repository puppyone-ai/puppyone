//! A new cloud computer's Server enrolls itself with the one-time code the
//! Cloud handed the machine (ADR-025 decision A): no person signs in, no
//! person's credential is sent.
use crate::agent::model_connections::fake_managed_cloud::{self, Enrollment, SharedCloud};
use crate::runtime::config::ServerConfig;
use crate::runtime::serve::{Seams, run_with};
use crate::runtime::testing::{ACCOUNT, DEVICE, Relay, gateways, shut_down, wait_until};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const CODE: &str = "Zk3qJ8tW1nR5yB0cV7xM2pL9sD4fG6hK-aE_uI0oP3w";

fn cloud(runtime: &tokio::runtime::Runtime) -> (SharedCloud, String) {
    let cloud: SharedCloud = Arc::default();
    cloud.lock().unwrap().enrollment = Some(Enrollment {
        code: CODE.into(),
        account: ACCOUNT.into(),
        device: DEVICE.into(),
        spent: None,
    });
    let origin = runtime.block_on(fake_managed_cloud::serve(cloud.clone()));
    (cloud, format!("{origin}/api/v1"))
}

/// What the cloud computer's launcher runs.
fn config(data_dir: &Path, api: &str, workspace: &Path) -> ServerConfig {
    ServerConfig::from_args(
        [
            "--headless",
            "--data-dir",
            &data_dir.to_string_lossy(),
            "--deployment",
            api,
            "--enroll-code-file",
            &data_dir.join("enroll-code").to_string_lossy(),
            "--share",
            &workspace.to_string_lossy(),
        ]
        .map(str::to_owned),
        |_| None,
        || PathBuf::from("/unused"),
        "0.6.0",
    )
    .unwrap()
}

fn start(config: ServerConfig, relay: &Relay) -> std::thread::JoinHandle<i32> {
    let seams = Seams {
        gateways: Some(gateways(relay)),
        ..Seams::default()
    };
    std::thread::spawn(move || run_with(&config, seams))
}

fn computer() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = temp.path().join("host");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    (temp, data_dir, workspace)
}

/// Match the Cloud launcher's same-directory rename. The Server already
/// watches this file and can submit an empty code between create and write.
fn deliver_code(data_dir: &Path, code: &str) {
    let pending = data_dir.join("enroll-code.tmp");
    std::fs::write(&pending, code).unwrap();
    std::fs::rename(pending, data_dir.join("enroll-code")).unwrap();
}

#[test]
fn cloud_workspace_enrolls_without_an_engine_or_an_implicit_agent_grant() {
    use po_server_runtime::process::{ServerModules, run_server};
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (_cloud, api) = cloud(&runtime);
    let (_temp, data_dir, workspace) = computer();
    deliver_code(&data_dir, CODE);
    let mut config = config(&data_dir, &api, &workspace);
    config.records = crate::runtime::config::Records::Cloud;
    let relay = Relay::default();
    let gateway = gateways(&relay);
    let modules = ServerModules {
        execute: Some(Arc::new(po_server_execute::NativeShell)),
        files: Some(po_server_files::module()),
        git: Some(po_server_git::service),
        terminal: Some(po_server_terminal::service),
        screen: Some(po_server_screen::sessions),
        ..Default::default()
    };
    let host = std::thread::spawn(move || {
        po_server_runtime::start(&config, modules, false, |mut options, _| {
            options.gateways = Some(gateway);
            run_server(&config.data_dir, &config.version, options)
        })
    });
    wait_until("device enrolls without an engine", || {
        relay.0.lock().unwrap().iter().any(|d| d == DEVICE)
    });
    let state = status(&data_dir);
    shut_down(&data_dir);
    assert_eq!(host.join().unwrap(), 0);
    assert_eq!(state["hostProfile"], "human-agent");
    assert_eq!(state["hostDeployment"], "cloud");
    assert_eq!(state["supported"]["execution"]["agent"], false);
    let folder = &state["folders"][0];
    assert_eq!(folder["writable"], true);
    assert_eq!(folder["execution"]["agent"], false);
    assert_eq!(folder["execution"]["git"], true);
    assert_eq!(folder["execution"]["terminal"], true);
    assert!(!data_dir.join("enroll-code").exists());
    assert!(!data_dir.join("agent-runtime").exists());
}

#[test]
fn a_new_cloud_computer_enrolls_with_its_code_and_shares_its_workspace() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (cloud, api) = cloud(&runtime);
    let (_temp, data_dir, workspace) = computer();
    deliver_code(&data_dir, &format!("{CODE}\n"));

    let relay = Relay::default();
    let host = start(config(&data_dir, &api, &workspace), &relay);
    // It connects as the device the code made it.
    wait_until("the Server connects as its enrolled device", || {
        relay.0.lock().unwrap().iter().any(|d| d == DEVICE)
    });
    {
        let cloud = cloud.lock().unwrap();
        let asked = cloud.to("POST", "/api/v1/hosts/devices/enroll");
        assert_eq!(asked.len(), 1);
        let body = &asked[0].body;
        assert_eq!(body["code"], CODE);
        assert_eq!(body["folder_name"], "workspace");
        assert_eq!(body["name"], "Cloud computer");
        assert!(uuid::Uuid::parse_str(body["folder_id"].as_str().unwrap()).is_ok());
        let key = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            body["public_key"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(key.len(), 32);
        // No person's credential: the code is the proof.
        assert!(asked[0].header("authorization").is_none());
    }
    // The code is spent: it leaves the disk.
    assert!(!data_dir.join("enroll-code").exists());
    // The workspace is shared, ready for the owner's Agents.
    let status = status(&data_dir);
    let folders = status["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1, "{status}");
    let root = crate::platform::paths::canonical_user_path(&workspace).unwrap();
    assert_eq!(folders[0]["rootPath"], root.to_string_lossy().as_ref());
    assert_eq!(folders[0]["writable"], true);
    assert_eq!(folders[0]["execution"]["agent"], true);
    assert_eq!(status["active"]["deviceId"], DEVICE);
    shut_down(&data_dir);
    assert_eq!(host.join().unwrap(), 0);

    // Started again (a reboot), it is still that device and asks nothing.
    relay.0.lock().unwrap().clear();
    let host = start(config(&data_dir, &api, &workspace), &relay);
    wait_until("the Server connects again", || {
        relay.0.lock().unwrap().iter().any(|d| d == DEVICE)
    });
    assert_eq!(
        cloud
            .lock()
            .unwrap()
            .to("POST", "/api/v1/hosts/devices/enroll")
            .len(),
        1
    );
    shut_down(&data_dir);
    assert_eq!(host.join().unwrap(), 0);
}

/// What the launcher on a cloud computer actually runs: its chat records in
/// the Cloud (`backend/agent-worker/layers/host/install.sh`).
fn cloud_records_config(data_dir: &Path, api: &str, workspace: &Path) -> ServerConfig {
    let mut config = config(data_dir, api, workspace);
    config.records = crate::runtime::config::Records::Cloud;
    config
}

#[test]
fn a_cloud_computer_keeping_its_records_in_the_cloud_enrolls_before_its_engine_starts() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (cloud, api) = cloud(&runtime);
    let (_temp, data_dir, workspace) = computer();
    let relay = Relay::default();
    let host = start(cloud_records_config(&data_dir, &api, &workspace), &relay);
    // Not a device yet, so it cannot keep Cloud records: it waits for its
    // code instead of quitting.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !host.is_finished(),
        "the Server quit before its code arrived"
    );

    deliver_code(&data_dir, &format!("{CODE}\n"));
    wait_until("the Server connects as its enrolled device", || {
        relay.0.lock().unwrap().iter().any(|d| d == DEVICE)
    });
    // Enrolled once, then the Server proper serves as that device.
    let status = status(&data_dir);
    assert_eq!(status["active"]["deviceId"], DEVICE, "{status}");
    assert_eq!(
        cloud
            .lock()
            .unwrap()
            .to("POST", "/api/v1/hosts/devices/enroll")
            .len(),
        1
    );
    assert!(!data_dir.join("enroll-code").exists());
    shut_down(&data_dir);
    assert_eq!(host.join().unwrap(), 0);
}

#[test]
fn a_server_waits_for_its_code_and_drops_one_the_cloud_refuses() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (cloud, api) = cloud(&runtime);
    let (_temp, data_dir, workspace) = computer();
    let relay = Relay::default();
    let host = start(config(&data_dir, &api, &workspace), &relay);
    // No code yet: it serves, enrolls nothing, connects as no one.
    let _ = status(&data_dir);
    assert!(cloud.lock().unwrap().requests.is_empty());

    // A code the Cloud refuses (spent, expired) is dropped, not retried.
    deliver_code(&data_dir, "a-code-the-cloud-never-issued-0000000000");
    wait_until("the refused code is dropped", || {
        !data_dir.join("enroll-code").exists()
    });
    assert!(relay.0.lock().unwrap().is_empty());

    // The machine's code arrives later: it enrolls then.
    deliver_code(&data_dir, CODE);
    wait_until("the Server connects as its enrolled device", || {
        relay.0.lock().unwrap().iter().any(|d| d == DEVICE)
    });
    shut_down(&data_dir);
    assert_eq!(host.join().unwrap(), 0);
}

#[test]
fn an_enrolling_server_needs_its_cloud_and_a_folder_to_share() {
    let parse = |args: &[&str]| {
        ServerConfig::from_args(
            args.iter().map(|a| a.to_string()),
            |_| None,
            || PathBuf::from("/data"),
            "0.6.0",
        )
    };
    assert!(
        parse(&[
            "--headless",
            "--enroll-code-file",
            "/data/code",
            "--share",
            "/workspace"
        ])
        .is_err()
    );
    assert!(
        parse(&[
            "--headless",
            "--deployment",
            "https://api.puppyone.ai/api/v1",
            "--enroll-code-file",
            "/data/code"
        ])
        .is_err()
    );
    let config = parse(&[
        "--headless",
        "--deployment",
        "https://api.puppyone.ai/api/v1",
        "--enroll-code-file",
        "/data/code",
        "--share",
        "/workspace",
    ])
    .unwrap();
    let enrollment = config.enrollment.unwrap();
    assert_eq!(enrollment.code_file, PathBuf::from("/data/code"));
    assert_eq!(enrollment.share, PathBuf::from("/workspace"));
    assert_eq!(enrollment.name, "Cloud computer");
}

/// The Server's status over its control channel, with its folders.
fn status(data_dir: &Path) -> serde_json::Value {
    crate::runtime::testing::control_call(data_dir, "status")
}
