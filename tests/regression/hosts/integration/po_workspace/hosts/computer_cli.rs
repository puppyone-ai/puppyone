use super::*;
use crate::workspace::hosts::testing::{FOLDER, fake};

#[tokio::test]
async fn only_the_selected_alias_and_current_turn_can_execute() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let lease = Lease::open(hosts, target, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint).to_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    for obsolete in [
        vec!["list"],
        vec!["bash", "CNM", "--", "true"],
        vec!["ssh", "-oProxyCommand", "echo"],
        vec!["ls", "CNM", "Home"],
        vec!["folders", "CNM"],
        vec!["read", "CNM", "Home", "notes"],
        vec!["exec", "CNM", "--", "true"],
        vec!["bash", "CNM", "--", "echo", "two"],
        vec!["bash", "CNM", "--", " "],
    ] {
        let args: Vec<_> = obsolete.into_iter().map(str::to_owned).collect();
        assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 2);
    }
    let mut args = ["ssh", "other", "echo ok"].map(str::to_owned);
    assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 2);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    args[1] = "CNM".into();
    #[cfg(unix)]
    {
        assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 0);
        assert_eq!(out, b"ok\n");
    }
    drop(lease);
    let failure = invoke(&dir, &args, &mut out, &mut err).await.unwrap_err();
    assert!(matches!(failure, InvocationError::Local(_)));
    assert!(!failure.to_string().contains("approval"));
}

#[test]
fn only_a_local_denial_before_dispatch_can_request_provider_approval() {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    let local = InvocationError::Local(denied()).to_string();
    assert!(local.contains("No command was sent"));
    assert!(local.contains("one-time approval"));
    assert!(!local.contains(UNKNOWN));
    let interrupted = InvocationError::Unconfirmed(denied()).to_string();
    assert!(interrupted.contains(UNKNOWN));
    assert!(!interrupted.contains("approval"));
}

#[tokio::test]
async fn stalled_request_does_not_block_a_second_caller_and_both_end_with_the_turn() {
    let root = tempfile::tempdir().unwrap();
    let hosts = Hosts::new(fake(root.path().to_owned()));
    let device = hosts.catalog().await.unwrap().remove(0);
    let lease = Lease::open(
        hosts,
        Target::resolve(&device, FOLDER).unwrap(),
        "Mac".into(),
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let mut stalled = local_ipc::connect(&lease.endpoint).await.unwrap();
    let mut out = Vec::new();
    let code = timeout(
        Duration::from_secs(2),
        invoke(dir, &["list".into()], &mut out, &mut Vec::new()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!((code, out), (2, Vec::new()));
    drop(lease);
    assert!(
        timeout(Duration::from_secs(2), stalled.read_u8())
            .await
            .unwrap()
            .is_err()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn dropping_the_lease_stops_two_concurrent_remote_processes() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let lease = Lease::open(
        hosts,
        Target::resolve(&device, FOLDER).unwrap(),
        "Mac".into(),
    )
    .await
    .unwrap();
    let launch = |name: &'static str| {
        let dir = Path::new(&lease.reference.endpoint).to_owned();
        tokio::spawn(async move {
            let script = format!("echo started > {name}; sleep 2; echo late > {name}.late");
            let args = ["ssh", "Mac", &script].map(str::to_owned);
            invoke(&dir, &args, &mut Vec::new(), &mut Vec::new()).await
        })
    };
    let (a, b) = (launch("one"), launch("two"));
    timeout(Duration::from_secs(4), async {
        while !root.path().join("one").exists() || !root.path().join("two").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(lease);
    for job in [a, b] {
        assert!(
            timeout(Duration::from_secs(1), job)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    }
    tokio::time::sleep(Duration::from_millis(2150)).await;
    for file in ["one.late", "two.late"] {
        assert!(
            !root.path().join(file).exists(),
            "{file} outlived the lease"
        );
    }
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn removing_a_computer_before_dispatch_prevents_a_tunnel() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let lease = Lease::open_checked(
        hosts,
        CommandAccess::Folder(Target::resolve(&device, FOLDER).unwrap()),
        "CNM".into(),
        Some(Arc::new(|| Box::pin(async { false }))),
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["ssh", "CNM", "echo ok"].map(str::to_owned);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 125);
    assert!(String::from_utf8(err).unwrap().contains("No command sent"));
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[tokio::test]
async fn folder_question_waits_for_exec_and_cancellation_is_final_for_the_turn() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let (request, mut question) = oneshot::channel();
    let access = CommandAccess::Ask {
        folders: vec![Target::resolve(&device, FOLDER).unwrap()],
        request,
    };
    let lease = Lease::open(hosts, access, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut args = ["ssh", "other", "echo ok"].map(str::to_owned);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 2);
    assert!(matches!(
        question.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    args[1] = "CNM".into();
    let (result, ()) = tokio::join!(invoke(dir, &args, &mut out, &mut err), async {
        drop(
            timeout(Duration::from_secs(3), question)
                .await
                .unwrap()
                .unwrap(),
        )
    });
    assert_eq!(result.unwrap(), 125);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 125);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn simultaneous_commands_use_one_explicit_project_choice() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let chosen = Target::resolve(&device, FOLDER).unwrap();
    let mut stale = chosen.clone();
    stale.revision += 1;
    let (request, question) = oneshot::channel();
    let access = CommandAccess::Ask {
        folders: vec![stale, chosen],
        request,
    };
    let lease = Lease::open(hosts, access, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let args = ["ssh", "CNM", "echo ok"].map(str::to_owned);
    let run = || async {
        let mut out = Vec::new();
        let code = invoke(dir, &args, &mut out, &mut Vec::new()).await.unwrap();
        assert_eq!((code, out), (0, b"ok\n".to_vec()));
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(run(), run(), async {
            let reply = question.await.unwrap();
            assert!(cloud.tunnels.lock().unwrap().is_empty());
            reply.send(1).unwrap();
        });
    })
    .await
    .unwrap();
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn stdio_uses_only_the_approved_arguments_once_and_revokes_on_drop() {
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let lease = Lease::open(hosts, target, "CNM".into()).await.unwrap();
    let server = stdio::Session::new().unwrap();
    let approved = json!({"computer":"CNM","command":"echo ok"});
    let call = stdio::Call::parse_tool(stdio::TOOL, &approved).unwrap();
    let run = |args: serde_json::Value| {
        let dir = server.directory().to_owned();
        tokio::task::spawn_blocking(move || {
            let response = stdio::request(
                &dir,
                &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                    "name":"computer_ssh","arguments":args
                }}),
            )
            .unwrap();
            response["result"].clone()
        })
    };
    assert_eq!(run(approved.clone()).await.unwrap()["isError"], true);
    let first = server.handoff(&call, &lease.reference).unwrap();
    assert!(server.handoff(&call, &lease.reference).is_err());
    for wrong in [
        json!({"computer":"other","command":"echo ok"}),
        json!({"computer":"CNM","command":"echo different"}),
        json!({"computer":"CNM","command":"echo ok","executable":"/tmp/other"}),
    ] {
        assert_eq!(run(wrong).await.unwrap()["isError"], true);
    }
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let (a, b) = tokio::join!(run(approved.clone()), run(approved.clone()));
    let replies = [a.unwrap(), b.unwrap()];
    assert_eq!(replies.iter().filter(|r| r["isError"] == false).count(), 1);
    let reply = replies.iter().find(|r| r["isError"] == false).unwrap();
    let result: serde_json::Value =
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(result["stdout"], "ok\n");
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
    drop(first);
    let cancelled = server.handoff(&call, &lease.reference).unwrap();
    drop(cancelled);
    assert_eq!(run(approved.clone()).await.unwrap()["isError"], true);
    let _stale = server.handoff(&call, &lease.reference).unwrap();
    drop(lease);
    assert_eq!(run(approved).await.unwrap()["isError"], true);
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 1);
}

#[test]
fn stdio_only_exposes_ssh_and_rejects_old_or_malformed_calls() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let reply = stdio::request(dir.path(), &json!({"id":1,"method":"tools/list"})).unwrap();
    let tools = reply["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "computer_ssh");
    assert_eq!(
        tools[0]["inputSchema"]["required"],
        json!(["computer", "command"])
    );
    let call = json!({"computer":"Mac", "command":"echo hello"});
    for tool in ["computer_exec", "computer_files"] {
        assert!(stdio::Call::parse_tool(tool, &call).is_none());
    }
    for invalid in [
        json!({"computer":"Mac","argv":["ls"]}),
        json!({"computer":"Mac","operation":"read","path":"foo"}),
        json!({"computer":"Mac","command":" "}),
        json!({"computer":"Mac","command":"echo\0ignored"}),
    ] {
        assert!(stdio::Call::parse_tool(stdio::TOOL, &invalid).is_none());
    }
}
