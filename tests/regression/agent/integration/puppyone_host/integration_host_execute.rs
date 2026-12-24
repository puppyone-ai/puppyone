//! Exercise the actual standalone binary, built without the Agent engine.
#![cfg(not(feature = "agent-runtime"))]

use po_workspace::workspace::hosts::{control, process::state_dir, remote::runtime};
use serde_json::json;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(root: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_puppyone-host"));
    cmd.env("PUPPYONE_HOST_DATA_DIR", root)
        .env_remove("PUPPYONE_HOST_DEPLOYMENT")
        .arg("--data-dir")
        .arg(root);
    cmd
}

#[test]
fn unattended_pairing_is_rejected_without_opening_a_browser() {
    let result = Command::new(env!("CARGO_BIN_EXE_puppyone-host"))
        .args(["--pair", "test"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("interactive terminal"));
}

#[test]
fn execute_only_rejects_cloud_configuration_before_claiming_an_identity() {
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
fn execute_only_uses_control_protocol_without_sharing_folders_or_starting_agents() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut host = Host(launch(root).spawn().unwrap());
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
                host.0.try_wait().unwrap().is_none(),
                "Host exited before IPC"
            );
            assert!(Instant::now() < deadline, "Host IPC timed out");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let s = peer.call("status", json!({})).await.unwrap();
        assert_eq!(s["hostVersion"], puppyone_host::HOST_VERSION);
        assert_eq!(s["hostProtocol"], control::HOST_PROTOCOL);
        assert_eq!(s["hostProfile"], "execute-only");
        assert!(s["machineId"].is_string());
        assert_eq!(s["folders"], json!([]));
        assert_eq!(s["supported"]["read"], false);
        assert_eq!(s["supported"]["write"], false);
        assert!(s["screenMode"].is_null() && s["sandbox"].is_null());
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
    while host.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "Host did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(host.0.wait().unwrap().success());
}
