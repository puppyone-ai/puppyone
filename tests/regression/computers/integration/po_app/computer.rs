use super::{Action, commands};
use po_client::server_access::{connections::ServerConnections, protocol::Capability};
use po_server_runtime::testing::{DEVICE, FOLDER, fake};

#[test]
fn only_explicit_noninteractive_commands_parse() {
    for args in [
        "list",
        "ssh host hostname",
        "execute",
        "execute host",
        "execute host ls -la",
        "ls --verbose",
        "bash host --folder project -- pwd",
        "bash host",
        "bash host ls",
        "bash host --",
        "bash host -- ls -la",
        "exec host -- ls",
        "folders host",
        "read host Home file",
        "ls host Home",
        "shell host",
        "login host",
        "exec host --folder -- ls",
    ] {
        let args: Vec<_> = args.split_whitespace().map(str::to_owned).collect();
        assert!(Action::parse(&args).is_none());
    }
    let args = ["execute", "Studio Mac", "ls -- 'a b'"].map(str::to_owned);
    assert_eq!(
        Action::parse(&args),
        Some(Action::Execute {
            computer: "Studio Mac",
            script: &args[2]
        })
    );
}

#[tokio::test]
async fn ambiguous_paused_managed_and_unauthorized_targets_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let servers = ServerConnections::new(fake(dir.path().to_owned()));
    let mut devices = servers.catalog().await.unwrap();
    assert!(commands::select(&devices, DEVICE, |_| None).is_ok());
    let mut other = devices[0].clone();
    other.id = uuid::Uuid::new_v4().to_string();
    other.online = false;
    devices.push(other);
    assert!(commands::select(&devices, "Studio Mac", |_| None).is_err());
    assert!(commands::select(&devices, &devices[1].id, |_| None).is_err());
    devices[1].managed_by = Some("cloud".into());
    assert!(commands::select(&devices, "Studio Mac", |_| None).is_err());
    devices[1].name = DEVICE.into();
    assert!(commands::select(&devices, DEVICE, |_| None).is_ok());
    let mut folder = devices[0].folders[0].clone();
    folder.id = uuid::Uuid::new_v4().to_string();
    devices[0].folders.push(folder);
    assert!(commands::select(&devices, DEVICE, |_| None).is_err());
    assert!(commands::select(&devices, DEVICE, |labels| Some(labels.len())).is_err());
    assert!(
        commands::select(&devices, DEVICE, |labels| labels
            .iter()
            .position(|label| label.contains(FOLDER)))
        .is_ok()
    );
    devices[0].folders.pop();
    let project = devices[0].folders[0].clone();
    devices[0].folders[0].is_home = true;
    assert!(commands::select(&devices, DEVICE, |_| None).is_err());
    devices[0].exec_grant = Some(uuid::Uuid::new_v4().to_string());
    assert!(commands::select(&devices, DEVICE, |_| None).is_ok());
    devices[0].inbound_paused = Some(true);
    assert!(commands::select(&devices, DEVICE, |_| None).is_err());
    devices[0].inbound_paused = None;
    devices[0].exec_grant = None;
    for denied in [Capability::Shell, Capability::Write] {
        devices[0].folders[0] = project.clone();
        devices[0].folders[0].capabilities.retain(|c| *c != denied);
        assert!(commands::select(&devices, DEVICE, |_| None).is_err());
    }
    devices[0].folders[0] = project;
    assert!(commands::select(&devices, DEVICE, |_| None).is_ok());
    devices[0].state = "paused".into();
    assert!(commands::select(&devices, DEVICE, |_| None).is_err());
    devices[0].state = "active".into();
    devices[0].managed_by = Some("cloud".into());
    assert!(commands::select(&devices, DEVICE, |_| None).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn cli_confirms_and_runs_one_literal_ssh_command_over_ssh() {
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = [
        "execute",
        "Studio Mac",
        r#"a='a b $(false)'
printf '%s\000' "$a" | cat
echo msg >&2
exit 13"#,
    ]
    .map(str::to_owned);
    let action = Action::parse(&args).unwrap();
    assert!(
        commands::execute(&servers, action, &mut out, &mut err, |prompt| {
            assert!(
                prompt.contains(DEVICE)
                    && prompt.contains(FOLDER)
                    && prompt.contains("a b $(false)")
            );
            false
        })
        .await
        .is_err()
    );
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let code = commands::execute(&servers, action, &mut out, &mut err, |_| true)
        .await
        .unwrap();
    assert_eq!(code, 13);
    assert_eq!(out, b"a b $(false)\0");
    assert_eq!(err, b"msg\n");
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn computer_ls_lists_devices_without_command_access_or_tunnels() {
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    for json in [false, true] {
        let mut args = vec!["ls".to_string()];
        if json {
            args.push("--json".into())
        }
        let action = Action::parse(&args).unwrap();
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            commands::execute(&servers, action, &mut out, &mut err, |_| panic!(
                "Listing cannot prompt for execution"
            ))
            .await
            .unwrap(),
            0
        );
        assert!(err.is_empty());
        if json {
            let rows: serde_json::Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(rows[0]["name"], "Studio Mac");
            assert_eq!(rows[0]["id"], DEVICE);
            assert_eq!(rows[0]["status"], "online");
            assert_eq!(rows[0]["shell"], "sh");
            assert!(rows[0].get("execGrant").is_none());
        } else {
            let printed = String::from_utf8(out).unwrap();
            assert!(
                printed.contains("Studio Mac")
                    && printed.contains("NAME")
                    && printed.contains("SHELL")
            );
        }
    }
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}
