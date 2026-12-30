use super::{Action, Scope, commands};
use po_client::application::computers::remote_commands::select;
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
    let args = ["@Studio Mac", "execute", "ls -- 'a b'"].map(str::to_owned);
    assert_eq!(
        Action::parse(&args),
        Some(Action::Execute {
            computer: "Studio Mac",
            scope: Scope::Auto,
            script: &args[2]
        })
    );
}

#[tokio::test]
async fn ambiguous_paused_managed_and_unauthorized_targets_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let servers = ServerConnections::new(fake(dir.path().to_owned()));
    let mut devices = servers.catalog().await.unwrap();
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_ok());
    let mut other = devices[0].clone();
    other.id = uuid::Uuid::new_v4().to_string();
    other.online = false;
    devices.push(other);
    assert!(select(&devices, "Studio Mac", Scope::Auto, |_| None).is_err());
    assert!(select(&devices, &devices[1].id, Scope::Auto, |_| None).is_err());
    devices[1].managed_by = Some("cloud".into());
    assert!(select(&devices, "Studio Mac", Scope::Auto, |_| None).is_err());
    devices[1].name = DEVICE.into();
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_ok());
    let mut folder = devices[0].folders[0].clone();
    folder.id = uuid::Uuid::new_v4().to_string();
    devices[0].folders.push(folder);
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
    assert!(select(&devices, DEVICE, Scope::Auto, |labels| Some(labels.len())).is_err());
    assert!(
        select(&devices, DEVICE, Scope::Auto, |labels| labels
            .iter()
            .position(|label| label.contains(FOLDER)))
        .is_ok()
    );
    devices[0].folders.pop();
    let project = devices[0].folders[0].clone();
    devices[0].folders[0].is_home = true;
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
    devices[0].exec_grant = Some(uuid::Uuid::new_v4().to_string());
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_ok());
    devices[0].inbound_paused = Some(true);
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
    devices[0].inbound_paused = None;
    devices[0].exec_grant = None;
    for denied in [Capability::Shell, Capability::Write] {
        devices[0].folders[0] = project.clone();
        devices[0].folders[0].capabilities.retain(|c| *c != denied);
        assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
    }
    devices[0].folders[0] = project;
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_ok());
    devices[0].state = "paused".into();
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
    devices[0].state = "active".into();
    devices[0].managed_by = Some("cloud".into());
    assert!(select(&devices, DEVICE, Scope::Auto, |_| None).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn cli_confirms_and_runs_one_literal_ssh_command_over_ssh() {
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = [
        "@Studio Mac",
        "execute",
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

#[test]
fn explicit_targets_and_scopes_are_unambiguous() {
    for line in [
        "execute CNM ls",
        "@ inspect",
        "@CNM execute --scope",
        "@CNM execute --folder",
        "@CNM execute --folder foo --scope computer ls",
        "@CNM execute --scope project ls",
        "@CNM inspect --folder foo",
        "@CNM execute ls -l",
        "@CNM execute --folder -x ls",
    ] {
        assert!(
            Action::parse(
                &line
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            )
            .is_none(),
            "{line}"
        );
    }
    for (key, value, scope) in [
        ("--folder", "My Folder", Scope::Folder("My Folder")),
        ("--scope", "computer", Scope::Computer),
    ] {
        let args = ["@CNM", "execute", key, value, "echo $HOME"].map(str::to_owned);
        assert_eq!(
            Action::parse(&args),
            Some(Action::Execute {
                computer: "CNM",
                scope,
                script: "echo $HOME"
            })
        );
    }
    assert_eq!(
        Action::parse(&["whoami".into(), "--json".into()]),
        Some(Action::Whoami { json: true })
    );
}

#[tokio::test]
async fn inspect_is_passive_and_explicit_selection_never_escalates() {
    use po_client::application::computers::remote_commands::candidates;
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let mut out = vec![];
    let action = Action::Inspect {
        computer: DEVICE,
        json: true,
    };
    commands::execute(&servers, action, &mut out, &mut vec![], |_| panic!())
        .await
        .unwrap();
    let data: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(data["execute"]["scopes"][0]["shell"], "sh");
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let mut devices = servers.catalog().await.unwrap();
    assert!(select(&devices, DEVICE, Scope::Computer, |_| panic!()).is_err());
    let grant = uuid::Uuid::new_v4().to_string();
    devices[0].exec_grant = Some(grant.clone());
    devices[0].platform = "win32".into();
    let choices = serde_json::to_value(candidates(&devices[0])).unwrap();
    assert_eq!(choices[1]["shell"], "PowerShell");
    assert!(!choices.to_string().contains(&grant));
    assert!(select(&devices, DEVICE, Scope::Folder("missing"), |_| panic!()).is_err());
    assert!(select(&devices, DEVICE, Scope::Computer, |_| panic!()).is_ok());
    assert!(select(&devices, DEVICE, Scope::Folder(FOLDER), |_| panic!()).is_ok());
    let mut folder = devices[0].folders[0].clone();
    let name = folder.name.clone();
    folder.id = uuid::Uuid::new_v4().to_string();
    devices[0].folders.push(folder);
    assert!(select(&devices, DEVICE, Scope::Folder(&name), |_| panic!()).is_err());
}

#[test]
fn json_diagnostics_have_a_stable_error_code() {
    let error = super::diagnostic(
        Action::Inspect {
            computer: "Unknown",
            json: true,
        },
        select(&[], "Unknown", Scope::Auto, |_| panic!())
            .err()
            .unwrap(),
    );
    let value: serde_json::Value = serde_json::from_str(&error).unwrap();
    assert_eq!(value["error"]["code"], "computer_not_found");
}

#[test]
fn app_arguments_cannot_supply_sources_scripts_or_grants() {
    for args in [
        "@Desk app ls",
        "@Desk app inspect ffmpeg --json",
        "@Desk app install ocr",
        "@Desk app update pdf-tools",
        "@Desk app repair ocr",
        "@Desk app uninstall ocr",
    ] {
        let argv: Vec<_> = args.split_whitespace().map(String::from).collect();
        assert!(matches!(Action::parse(&argv), Some(Action::App { .. })));
    }
    for args in [
        "@Desk app ls secret",
        "@Desk app install",
        "@Desk app update ../ffmpeg",
        "@Desk app install https://example.org",
        "@Desk app run ocr",
        "@Desk app install --json",
        "@Desk app inspect ffmpeg --scope computer",
        "@Desk app update foo;ls",
        "@Desk app install foo --version 2",
    ] {
        let argv: Vec<_> = args.split_whitespace().map(String::from).collect();
        assert!(Action::parse(&argv).is_none(), "{args}");
    }
}
