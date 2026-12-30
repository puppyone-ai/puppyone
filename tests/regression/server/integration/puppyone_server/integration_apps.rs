//! In-memory Cloud, actual SSH, Client, Server module and filesystem.
use po_client::{
    application::{
        apps::{self, Action, Request, Response},
        computers::remote_commands,
    },
    server_access::connections::ServerConnections,
};
use po_server_runtime::testing::{ACCOUNT, APPS_CALLER, DEVICE, fake};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, sync::Arc};

#[tokio::test]
async fn apps_work_without_computer_exec_and_revocation_is_live() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("apps");
    fs::create_dir_all(root.join("artifacts")).unwrap();
    let bytes = b"verified local fixture";
    let sha = format!("{:x}", Sha256::digest(bytes));
    fs::write(root.join("artifacts").join(&sha), bytes).unwrap();
    fs::write(
        root.join("registry.json"),
        json!({
            "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "packages":[{"id":"example","origin":"app","version":"1","sha256":sha},
                {"id":"hidden","origin":"app","version":"1","sha256":sha}]
        })
        .to_string(),
    )
    .unwrap();
    let policy = root.join("policy.json");
    fs::write(&policy,json!({"account":ACCOUNT,"device":DEVICE,"grants":[
        {"caller":APPS_CALLER,"id":"example","action":"install","once":"ac72ca36-07f6-41f9-bd89-66d48568df06"},
        {"caller":APPS_CALLER,"id":"example","action":"inspect"},
        {"caller":APPS_CALLER,"id":"example","action":"list"},
        {"caller":APPS_CALLER,"id":"hidden","action":"list","once":"40405059-5da6-447c-a2ed-b36f233aceae"},
        {"caller":DEVICE,"id":"hidden","action":"inspect"}
    ]}).to_string()).unwrap();
    let mut cloud = fake(tmp.path().to_owned());
    Arc::get_mut(&mut cloud)
        .unwrap()
        .enable_apps(puppyone_server::modules().apps.unwrap(), tmp.path());
    let connections = ServerConnections::new(cloud.clone());
    let devices = remote_commands::directory(&connections).await.unwrap();
    assert!(devices[0].exec_grant.is_none());
    let call = |action, id: Option<&'static str>| {
        let request = Request {
            action,
            id: id.map(String::from),
        };
        let (a, b) = (&connections, &devices);
        async move { apps::request(a, b, "Studio Mac", &request).await }
    };
    let id = Some("example");
    assert!(
        matches!(call(Action::Install,id).await.unwrap(),Response::Change{status,..} if status=="installed")
    );
    assert_eq!(
        call(Action::Install, id).await.unwrap_err().code,
        "permission_denied"
    );
    assert_eq!(
        call(Action::Uninstall, id).await.unwrap_err().code,
        "permission_denied"
    );
    assert_eq!(
        call(Action::Inspect, Some("hidden"))
            .await
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert!(
        matches!(call(Action::Inspect,id).await.unwrap(),Response::Inspect(app) if app.healthy)
    );
    assert!(
        matches!(call(Action::List,None).await.unwrap(),Response::List(items) if items.len()==1)
    );
    assert!(
        root.join("used-40405059-5da6-447c-a2ed-b36f233aceae")
            .exists()
    );
    assert!(
        matches!(call(Action::List,None).await.unwrap(),Response::List(items) if items.len()==1)
    );
    fs::remove_file(&policy).unwrap();
    assert_eq!(
        call(Action::Inspect, id).await.unwrap_err().code,
        "permission_denied"
    );
    assert!(
        cloud
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .all(|url| url.ends_with("/apps"))
    );
}

#[tokio::test]
async fn missing_module_never_falls_back_to_execute() {
    let tmp = tempfile::tempdir().unwrap();
    let cloud = fake(tmp.path().to_owned());
    let connections = ServerConnections::new(cloud.clone());
    let devices = remote_commands::directory(&connections).await.unwrap();
    let req = Request {
        action: Action::List,
        id: None,
    };
    assert!(
        apps::request(&connections, &devices, "Studio Mac", &req)
            .await
            .is_err()
    );
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}

#[test]
fn local_profile_commands_publish_verify_and_restore_the_selected_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("host-service").join("apps");
    fs::create_dir_all(root.join("artifacts")).unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_puppyone-server"))
            .env("PUPPYONE_ISOLATED_HOST", "1")
            .env("PUPPYONE_RUST_DATA_DIR", tmp.path())
            .env("PUPPYONE_HOST_DATA_DIR", tmp.path())
            .arg("--apps")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    assert_eq!(run(&["reconcile"]), json!([]));
    for (version, status) in [("1", "installed"), ("2", "updated")] {
        let sha = format!("{:x}", Sha256::digest(version.as_bytes()));
        fs::write(root.join("artifacts").join(&sha), version).unwrap();
        fs::write(
            root.join("registry.json"),
            json!({
                "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
                "packages":[{"id":"tool","origin":"app","version":version,"sha256":sha}]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(root.join("profile.json"), json!({"tool":sha}).to_string()).unwrap();
        assert_eq!(run(&["reconcile"])[0]["status"], status);
        assert_eq!(run(&["reconcile"])[0]["status"], "unchanged");
        let path = run(&["path", "tool"]);
        assert_eq!(fs::read_to_string(path.as_str().unwrap()).unwrap(), version);
    }
    assert_eq!(run(&["rollback", "tool"])["version"], "1");
    let path = run(&["path", "tool"]);
    assert_eq!(fs::read_to_string(path.as_str().unwrap()).unwrap(), "1");
}
