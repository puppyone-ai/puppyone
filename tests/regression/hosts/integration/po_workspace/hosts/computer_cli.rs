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
    let dir = Path::new(&lease.reference.executable)
        .parent()
        .unwrap()
        .to_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        invoke(&dir, &["list".into()], &mut out, &mut err)
            .await
            .unwrap(),
        0
    );
    assert_eq!(out, b"CNM\n");
    let mut args = ["exec", "other", "--", "echo", "ok"].map(str::to_owned);
    assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 2);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    args[1] = "CNM".into();
    #[cfg(unix)]
    {
        assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 0);
        assert_eq!(out, b"CNM\nok\n");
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
    let dir = Path::new(&lease.reference.executable).parent().unwrap();
    let mut stalled = local_ipc::connect(&lease.endpoint).await.unwrap();
    let mut out = Vec::new();
    let code = timeout(
        Duration::from_secs(2),
        invoke(dir, &["list".into()], &mut out, &mut Vec::new()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!((code, out), (0, b"Mac\n".to_vec()));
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
        let dir = Path::new(&lease.reference.executable)
            .parent()
            .unwrap()
            .to_owned();
        tokio::spawn(async move {
            let script = format!("echo started > {name}; sleep 2; echo late > {name}.late");
            let args = ["exec", "Mac", "--", "sh", "-c", &script].map(str::to_owned);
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
async fn mentioning_a_computer_without_a_project_never_opens_a_tunnel() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let lease = Lease::open(
        Hosts::new(cloud.clone()),
        CommandAccess::MentionOnly,
        "CNM".into(),
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.executable).parent().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        invoke(dir, &["list".into()], &mut out, &mut err)
            .await
            .unwrap(),
        0
    );
    assert_eq!(out, b"CNM\n");
    let args = ["exec", "CNM", "--", "echo", "ok"].map(str::to_owned);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 125);
    assert!(String::from_utf8(err).unwrap().contains("Terminal"));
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
    let dir = Path::new(&lease.reference.executable).parent().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    invoke(dir, &["list".into()], &mut out, &mut err)
        .await
        .unwrap();
    let mut args = ["exec", "other", "--", "echo", "ok"].map(str::to_owned);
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
    let dir = Path::new(&lease.reference.executable).parent().unwrap();
    let args = ["exec", "CNM", "--", "echo", "ok"].map(str::to_owned);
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
    let approved = json!({"computer":"CNM","argv":["echo","ok"]});
    let call = stdio::Call::parse_tool(stdio::TOOL, &approved).unwrap();
    let run = |args: serde_json::Value| {
        let dir = server.directory().to_owned();
        tokio::task::spawn_blocking(move || {
            let response = stdio::request(
                &dir,
                &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                    "name":"computer_exec","arguments":args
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
        json!({"computer":"other","argv":["echo","ok"]}),
        json!({"computer":"CNM","argv":["echo","different"]}),
        json!({"computer":"CNM","argv":["echo","ok"],"executable":"/tmp/other"}),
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

#[tokio::test]
async fn approved_file_requests_work_without_terminal_and_stay_in_the_selected_folder() {
    use crate::workspace::hosts::{
        files::{Folders, Grant},
        protocol::Capability,
        testing::{DEVICE, fake_computer},
    };
    use serde_json::json;
    struct ReadOnly(std::path::PathBuf);
    impl Folders for ReadOnly {
        fn resolve(&self, folder: &str) -> Option<Grant> {
            (folder == FOLDER).then(|| Grant {
                root: self.0.clone(),
                active: true,
                capabilities: vec![Capability::Read],
            })
        }
    }
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("sample.txt"), "fixture").unwrap();
    let cloud = fake_computer(
        DEVICE,
        Arc::new(ReadOnly(
            crate::platform::paths::canonical_user_path(root.path()).unwrap(),
        )),
        None,
    );
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let read = Target::readable(&device, FOLDER).unwrap();
    let lease = Lease::open_with_files(
        hosts,
        CommandAccess::MentionOnly,
        "CNM".into(),
        vec![("Home".into(), read)],
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.executable).parent().unwrap();
    for args in [
        vec!["ls", "Other", "Home"],
        vec!["ls", "CNM", "Other"],
        vec!["read", "CNM", "Home", "../x"],
        vec!["exec", "CNM", "--", "ls"],
    ] {
        let args: Vec<_> = args.into_iter().map(str::to_owned).collect();
        assert_ne!(
            invoke(dir, &args, &mut vec![], &mut vec![]).await.unwrap(),
            0
        );
    }
    let mut out = vec![];
    assert_eq!(
        invoke(
            dir,
            &["folders".into(), "CNM".into()],
            &mut out,
            &mut vec![]
        )
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out).unwrap(),
        json!({"folders":["Home"]})
    );
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let server = stdio::Session::new().unwrap();
    for (operation, path, expected) in [
        ("list", "", "sample.txt"),
        ("read", "sample.txt", "fixture"),
    ] {
        let args = json!({"computer":"CNM","operation":operation,"folder":"Home","path":path});
        let call = stdio::Call::parse_tool(stdio::FILES, &args).unwrap();
        assert!(stdio::Call::parse_tool(stdio::TOOL, &args).is_none());
        let _approval = server.handoff(&call, &lease.reference).unwrap();
        let directory = server.directory().to_owned();
        tokio::task::spawn_blocking(move || {
            let message=json!({"id":7,"method":"tools/call","params":{"name":stdio::FILES,"arguments":args}});
            let reply=stdio::request(&directory,&message).unwrap();
            assert_eq!(reply["result"]["isError"],false,"{reply}");
            assert!(reply.to_string().contains(expected));
            assert!(!reply.to_string().contains("display_path"));
            assert_eq!(stdio::request(&directory,&message).unwrap()["result"]["isError"],true);
        }).await.unwrap();
    }
    assert_eq!(cloud.tunnels.lock().unwrap().len(), 2);
}
