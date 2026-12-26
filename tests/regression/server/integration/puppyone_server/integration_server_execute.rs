//! Exercise the actual standalone binary, built without the Agent engine.
#![cfg(not(feature = "agent-runtime"))]

use po_transport::{control, relay::runtime};
use po_server_runtime::process::state_dir;
use serde_json::json;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(root: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_puppyone-server"));
    cmd.env("PUPPYONE_HOST_DATA_DIR", root)
        .env_remove("PUPPYONE_HOST_DEPLOYMENT")
        .arg("--data-dir")
        .arg(root);
    cmd
}

#[test]
fn unattended_pairing_is_rejected_without_opening_a_browser() {
    let result = Command::new(env!("CARGO_BIN_EXE_puppyone-server"))
        .args([
            if cfg!(feature = "screen") {
                "--pair-screen"
            } else {
                "--pair"
            },
            "test",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("interactive terminal"));
}

#[cfg(not(feature = "files"))]
#[test]
fn personal_only_build_rejects_cloud_configuration_before_claiming_an_identity() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["--headless"][..],
        &[
            "--deployment",
            "https://example.org/api/v1",
            "--records",
            "cloud",
        ],
        &["--headless", "--cli-manifest", "manifest.json"],
    ] {
        let result = launch(dir.path()).args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains("personal profile"));
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn standalone_personal_server() {
    check_server(false)
}

#[cfg(feature = "files")]
#[test]
fn cloud_server_without_an_agent_does_not_offer_personal_device_grants() {
    check_server(true)
}

#[cfg(feature = "files")]
#[test]
fn managed_agent_installation_requires_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let result = launch(dir.path())
        .args(["--headless", "--cli-manifest", "manifest.json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("Agent Runtime"));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

fn check_server(cloud: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cmd = launch(root);
    if cloud {
        cmd.args([
            "--headless",
            "--records",
            "cloud",
            "--deployment",
            "http://127.0.0.1:1/api/v1",
        ]);
    }
    let mut server = Server(cmd.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    runtime().block_on(async {
        let peer = loop {
            if let Ok(peer) = control::connect(
                &state_dir(root),
                "desktop",
                Arc::new(|_, _| Box::pin(async { Err("signed out".into()) })),
                Arc::new(|_, _| {}),
                || {},
            )
            .await
            {
                break peer;
            }
            assert!(
                server.0.try_wait().unwrap().is_none(),
                "Server exited before IPC"
            );
            assert!(Instant::now() < deadline, "Server IPC timed out");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let s = peer.call("status", json!({})).await.unwrap();
        assert_eq!(s["hostVersion"], puppyone_server::SERVER_VERSION);
        assert_eq!(s["hostProtocol"], control::SERVER_PROTOCOL);
        let modules = puppyone_server::modules();
        assert_eq!(s["hostProfile"], modules.profile());
        assert_eq!(s["hostModules"], json!(modules.installed()));
        assert_eq!(
            s["hostDeployment"],
            if cloud { "cloud" } else { "personal" }
        );
        assert_eq!(s["machineId"].is_string(), !cloud);
        assert_eq!(s["folders"], json!([]));
        assert_eq!(s["supported"]["execution"]["agent"], false);
        if !cfg!(feature = "files") {
            assert_eq!(s["supported"]["read"], false);
            assert_eq!(s["supported"]["write"], false);
            assert!(s["sandbox"].is_null());
        } else if cloud {
            assert_eq!(s["supported"]["read"], true);
            assert!(s["deviceExec"].is_null());
            let owner = json!({"accountId":"1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f",
                               "deviceId":"0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f"});
            assert_eq!(
                peer.call("registryList", owner.clone()).await.unwrap(),
                json!([])
            );
            let mut denied = owner;
            denied["folderId"] = json!("6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f");
            denied["agent"] = json!(true);
            assert_eq!(
                peer.call("registrySetExecution", denied.clone())
                    .await
                    .unwrap_err(),
                "sandbox_unavailable"
            );
            assert!(peer.call("registryRemove", denied).await.is_err());
        }
        if cloud || !cfg!(feature = "screen") {
            assert!(s["screenMode"].is_null());
        }
        if !cfg!(feature = "execute") {
            assert!(s["deviceExec"].is_null());
        }
        assert_ne!(s["deviceExec"], true);
        for (name, args) in [
            ("setDeviceExec", json!({"enabled":true})),
            ("setScreenAccess", json!({"mode":"control"})),
            ("registryRegister", json!({"rootPath":root})),
            ("registryList", json!({})),
            ("sessionStatuses", json!({})),
        ] {
            assert!(
                peer.call(name, args).await.is_err(),
                "{name} unexpectedly available"
            );
        }
        assert!(!root.join("agent-runtime").exists());
        assert!(!root.join("chats.sqlite").exists());
        peer.call("shutdown", json!({})).await.unwrap();
    });
    while server.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "Server did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(server.0.wait().unwrap().success());
}
