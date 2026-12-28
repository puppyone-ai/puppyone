use super::*;
#[cfg(unix)]
use crate::server_access::protocol::Capability;
use po_server_runtime::testing::{FOLDER, fake};
use std::sync::Arc;

#[tokio::test]
async fn desktop_and_computer_do_not_share_authority() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let selected = Target::resolve(&device, FOLDER).unwrap();
    let desktop = servers.access(FOLDER).await.unwrap();
    #[cfg(unix)]
    let _terminal = desktop.terminal("shell", 80, 24).await.unwrap();
    desktop.files().await.unwrap();
    let (restricted, _) = servers.connect(FOLDER, Some(&selected)).await.unwrap();
    assert!(restricted.files().await.is_err());
    assert!(restricted.agent_session().await.is_err());
    assert!(restricted.terminal("shell", 80, 24).await.is_err());
    assert!(restricted.exec("puppyone-agent claude").await.is_err());
    let _one = restricted.exec("echo ok").await.unwrap();
    assert!(restricted.exec("echo again").await.is_err());
    assert!(Arc::ptr_eq(
        &desktop,
        &servers.access(FOLDER).await.unwrap()
    ));
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn command_runs_once_in_selected_folder_preserving_arguments_and_streams() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("test"), "hello").unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let args = [
        "sh",
        "-c",
        r#"cat test; printf '%s' "$1"; echo error >&2; exit 7"#,
        "sh",
        "a'b $(false)",
    ]
    .map(str::to_owned);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut cmd = servers.execute_command(&target, &args).await.unwrap();
    let code = loop {
        match cmd.next_output().await.unwrap() {
            Output::Stdout(buf) => out.extend(buf),
            Output::Stderr(buf) => err.extend(buf),
            Output::Exit(code) => break code,
        }
    };
    assert_eq!(
        (out, err, code),
        (b"helloa'b $(false)".to_vec(), b"error\n".to_vec(), 7)
    );
    let mut stale = target.clone();
    stale.registration = uuid::Uuid::new_v4().to_string();
    assert!(servers.execute_command(&stale, &args).await.is_err());
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
    let mut changed = device.clone();
    changed.folders[0]
        .capabilities
        .retain(|cap| *cap != Capability::Write);
    assert!(!target.matches(&changed, FOLDER));
    changed = device.clone();
    changed.managed_by = Some("cloud".into());
    assert!(!target.matches(&changed, FOLDER));
    assert!(command(&[]).is_err());
    assert!(command(&["x\0y".into()]).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn disconnect_after_stdout_is_unknown_and_never_replayed() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let args = ["sh", "-c", "echo started; sleep 8"].map(str::to_owned);
    let mut command = servers.execute_command(&target, &args).await.unwrap();
    assert!(matches!(command.next_output().await, Ok(Output::Stdout(_))));
    cloud.disconnect();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(3), command.next_output())
        .await
        .unwrap();
    assert!(matches!(outcome, Err(e) if e.outcome_unknown));
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn withdrawing_shell_stops_exec_but_keeps_file_access() {
    use po_server_runtime::{
        files::{Folders, Grant},
        testing::{DEVICE, fake_computer},
    };
    use crate::server_access::protocol::Request;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Shared(tempfile::TempDir, AtomicBool);
    impl Folders for Shared {
        fn resolve(&self, id: &str) -> Option<Grant> {
            let mut capabilities = vec![Capability::Read, Capability::Write];
            if self.1.load(Ordering::SeqCst) {
                capabilities.push(Capability::Shell);
            }
            (id == FOLDER).then(|| Grant {
                root: crate::platform::paths::canonical_user_path(self.0.path()).unwrap(),
                active: true,
                capabilities,
            })
        }
    }
    let shared = Arc::new(Shared(tempfile::tempdir().unwrap(), AtomicBool::new(true)));
    let cloud = fake_computer(DEVICE, shared.clone(), None);
    let servers = ServerConnections::new(cloud.clone());
    let desktop = servers.access(FOLDER).await.unwrap();
    let files = desktop.files().await.unwrap();
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let args = ["sh", "-c", "echo ready; sleep 8"].map(str::to_owned);
    let mut cmd = servers.execute_command(&target, &args).await.unwrap();
    assert!(matches!(cmd.next_output().await, Ok(Output::Stdout(_))));
    shared.1.store(false, Ordering::SeqCst);
    cloud.enforce();
    let output = tokio::time::timeout(std::time::Duration::from_secs(3), cmd.next_output())
        .await
        .unwrap();
    assert!(matches!(output,Err(e) if e.outcome_unknown));
    assert!(servers.execute_command(&target, &args).await.is_err());
    files
        .request(&Request::List {
            path: String::new(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn one_read_does_not_confer_other_actions_even_on_a_writable_server() {
    use crate::server_access::protocol::Request;
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(crate::platform::paths::canonical_user_path(root.path()).unwrap());
    let servers = ServerConnections::new(cloud);
    let mut device = servers.catalog().await.unwrap().remove(0);
    device.folders[0].is_home = true;
    assert!(Target::resolve(&device, FOLDER).is_none());
    let target = Target::readable(&device, FOLDER).unwrap();
    assert!(
        servers
            .execute_command(&target, &["echo".into()])
            .await
            .is_err()
    );
    let (reader, _) = servers.connect(FOLDER, Some(&target)).await.unwrap();
    assert!(reader.agent_session().await.is_err());
    assert!(reader.terminal("shell", 80, 24).await.is_err());
    assert!(reader.exec("echo refused").await.is_err());
    let files = reader.files().await.unwrap();
    let list = Request::List {
        path: String::new(),
    };
    assert!(files.request(&list).await.is_ok());
    assert!(files.request(&list).await.is_err());
    let (reader, _) = servers.connect(FOLDER, Some(&target)).await.unwrap();
    let write = Request::Write {
        path: "deny".into(),
        content_base64: "YWJj".into(),
        expected_revision: Some(None),
    };
    assert!(reader.files().await.unwrap().request(&write).await.is_err());
    assert!(!root.path().join("deny").exists());
    device.folders[0].revision += 1;
    assert!(!target.matches(&device, FOLDER));
}

#[tokio::test]
async fn device_exec_is_opt_in_single_use_and_never_inherits_folder_authority() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().into());
    let servers = ServerConnections::new(cloud.clone());
    assert!(Target::device(&servers.catalog().await.unwrap()[0]).is_none());
    let grant = uuid::Uuid::new_v4().to_string();
    cloud.device_exec(Some(grant.clone()));
    let mut device = servers.catalog().await.unwrap().remove(0);
    device.folders.clear();
    let target = Target::device(&device).unwrap();
    assert_ne!(target.folder_revision().0, grant);
    assert!(servers.connect(&grant, None).await.is_err());
    let (access, _) = servers.connect(&grant, Some(&target)).await.unwrap();
    assert!(access.files().await.is_err());
    assert!(access.agent_session().await.is_err());
    assert!(access.terminal("shell", 80, 24).await.is_err());
    assert!(access.exec("puppyone-agent claude").await.is_err());
    let _first = access.exec("echo relay").await.unwrap();
    assert!(access.exec("echo again").await.is_err());
    assert!(cloud.tunnels.lock().unwrap()[0].ends_with(&format!(
        "/api/v1/hosts/devices/{}/tunnel",
        device.registration()
    )));
    if crate::platform::process::unprivileged_user() {
        let mut command = servers
            .execute_client(&target)
            .execute("echo relay")
            .await
            .unwrap();
        let mut stdout = Vec::new();
        loop {
            match command.next_output().await.unwrap() {
                Output::Stdout(data) => stdout.extend(data),
                Output::Exit(code) => {
                    assert_eq!(code, 0);
                    break;
                }
                Output::Stderr(_) => panic!("unexpected stderr"),
            }
        }
        assert_eq!(String::from_utf8(stdout).unwrap().trim(), "relay");
    }
    let (open, _) = servers.connect(&grant, Some(&target)).await.unwrap();
    cloud.device_exec(None);
    assert!(open.exec("echo denied").await.is_err());
    cloud.device_exec(Some(uuid::Uuid::new_v4().to_string()));
    assert!(
        servers
            .execute_client(&target)
            .execute("echo stale")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn detached_chat_cannot_dispatch_after_dialing() {
    let root = tempfile::tempdir().unwrap();
    let servers = ServerConnections::new(fake(root.path().to_owned()));
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let check: cli::CheckAttachment = Arc::new(|| Box::pin(async { false }));
    let refused = servers
        .execute_client(&target)
        .dispatch("echo hello", Some(check))
        .await;
    assert!(matches!(refused, Err(error) if error.code == "not_allowed"));
}
