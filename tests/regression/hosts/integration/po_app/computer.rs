use super::{Action, commands};
use po_workspace::workspace::hosts::{
    protocol::Capability,
    remote::Hosts,
    testing::{DEVICE, FOLDER, fake},
};

#[test]
fn only_explicit_noninteractive_commands_parse() {
    for args in [
        "exec host",
        "exec host ls",
        "exec host --",
        "shell host",
        "login host",
        "exec host --folder -- ls",
    ] {
        let args: Vec<_> = args.split_whitespace().map(str::to_owned).collect();
        assert!(Action::parse(&args).is_none());
    }
    let args = [
        "exec",
        "Studio Mac",
        "--folder",
        "web",
        "--",
        "ls",
        "--",
        "a b",
        "",
    ]
    .map(str::to_owned);
    assert_eq!(
        Action::parse(&args),
        Some(Action::Exec {
            computer: "Studio Mac",
            folder: Some("web"),
            argv: &args[5..]
        })
    );
}

#[tokio::test]
async fn ambiguous_paused_managed_and_unauthorized_targets_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let hosts = Hosts::new(fake(dir.path().to_owned()));
    let mut devices = hosts.catalog().await.unwrap();
    assert!(commands::select(&devices, DEVICE, None).is_ok());
    let mut other = devices[0].clone();
    other.id = uuid::Uuid::new_v4().to_string();
    other.online = false;
    devices.push(other);
    assert!(commands::select(&devices, "Studio Mac", None).is_err());
    assert!(commands::select(&devices, &devices[1].id, None).is_err());
    devices[1].name = DEVICE.into();
    assert!(commands::select(&devices, DEVICE, Some("notes")).is_ok());
    let mut folder = devices[0].folders[0].clone();
    folder.id = uuid::Uuid::new_v4().to_string();
    devices[0].folders.push(folder);
    assert!(commands::select(&devices, DEVICE, None).is_err());
    assert!(commands::select(&devices, DEVICE, Some("notes")).is_err());
    assert!(commands::select(&devices, DEVICE, Some(FOLDER)).is_ok());
    devices[0].folders[0]
        .capabilities
        .retain(|c| *c != Capability::Write);
    assert!(commands::select(&devices, DEVICE, Some(FOLDER)).is_err());
    devices[0].state = "paused".into();
    assert!(commands::select(&devices, DEVICE, None).is_err());
    devices[0].state = "active".into();
    devices[0].managed_by = Some("cloud".into());
    assert!(commands::select(&devices, DEVICE, None).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn cli_lists_without_connecting_then_executes_once_over_ssh() {
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    commands::execute(&hosts, Action::List, &mut out, &mut err, |_| {
        panic!("list prompted")
    })
    .await
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains(DEVICE) && text.contains(FOLDER));
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let mut out = Vec::new();
    let args = [
        "exec",
        "Studio Mac",
        "--folder",
        "notes",
        "--",
        "sh",
        "-c",
        r#"printf '%s\000' "$1"; echo msg >&2; exit 13"#,
        "sh",
        "a b $(false)",
    ]
    .map(str::to_owned);
    let action = Action::parse(&args).unwrap();
    assert!(
        commands::execute(&hosts, action, &mut out, &mut err, |prompt| {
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
    let code = commands::execute(&hosts, action, &mut out, &mut err, |_| true)
        .await
        .unwrap();
    assert_eq!(code, 13);
    assert_eq!(out, b"a b $(false)\0");
    assert_eq!(err, b"msg\n");
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}
