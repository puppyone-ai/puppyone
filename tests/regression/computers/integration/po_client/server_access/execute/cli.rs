use super::*;
use po_server_runtime::testing::{FOLDER, fake};

#[tokio::test]
async fn only_the_selected_alias_and_current_turn_can_execute() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let lease = Lease::open(servers, target, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint).to_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    for obsolete in [
        vec!["list"],
        vec!["bash", "CNM", "--", "true"],
        vec!["execute", "-oProxyCommand", "echo"],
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
    let mut args = ["execute", "other", "echo ok"].map(str::to_owned);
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
    let servers = ServerConnections::new(fake(root.path().to_owned()));
    let device = servers.catalog().await.unwrap().remove(0);
    let lease = Lease::open(
        servers,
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
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let lease = Lease::open(
        servers,
        Target::resolve(&device, FOLDER).unwrap(),
        "Mac".into(),
    )
    .await
    .unwrap();
    let launch = |name: &'static str| {
        let dir = Path::new(&lease.reference.endpoint).to_owned();
        tokio::spawn(async move {
            let script = format!("echo started > {name}; sleep 2; echo late > {name}.late");
            let args = ["execute", "Mac", &script].map(str::to_owned);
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
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let lease = Lease::open_checked(
        servers,
        CommandAccess::Folder(Target::resolve(&device, FOLDER).unwrap()),
        "CNM".into(),
        Some(Arc::new(|| Box::pin(async { false }))),
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["execute", "CNM", "echo ok"].map(str::to_owned);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 125);
    assert!(String::from_utf8(err).unwrap().contains("No command sent"));
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[tokio::test]
async fn folder_question_waits_for_exec_and_cancellation_is_final_for_the_turn() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let (request, mut question) = oneshot::channel();
    let access = CommandAccess::Ask {
        folders: vec![Target::resolve(&device, FOLDER).unwrap()],
        request,
    };
    let lease = Lease::open(servers, access, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut args = ["execute", "other", "echo ok"].map(str::to_owned);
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
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let chosen = Target::resolve(&device, FOLDER).unwrap();
    let mut stale = chosen.clone();
    stale.revision += 1;
    let (request, question) = oneshot::channel();
    let access = CommandAccess::Ask {
        folders: vec![stale, chosen],
        request,
    };
    let lease = Lease::open(servers, access, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let args = ["execute", "CNM", "echo ok"].map(str::to_owned);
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

#[tokio::test]
async fn chat_cli_lists_only_live_selections_and_never_borrows_another_chats_lease() {
    use crate::agent::contract::session_port::ComputerReferences;
    use session::Managed;
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let lease = |name: &str| {
        Lease::open(
            servers.clone(),
            Target::resolve(&device, FOLDER).unwrap(),
            name.into(),
        )
    };
    let first = lease("CNM").await.unwrap();
    let second = lease("Ding").await.unwrap();
    let a = ChatSession::new().unwrap();
    let b = ChatSession::new().unwrap();
    let load = |ctx: &ChatSession| Managed::load(ctx.directory()).unwrap();
    assert!(load(&a).list().await.unwrap().is_empty());
    let both = ComputerReferences::Many(vec![first.reference.clone(), second.reference.clone()]);
    a.bind(&both).unwrap();
    b.bind(&ComputerReferences::One(second.reference.clone()))
        .unwrap();
    let rows = load(&a).list().await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["CNM", "Ding"]
    );
    let mut rendered = vec![];
    write_list(&rows, true, &mut rendered).unwrap();
    let rendered = String::from_utf8(rendered).unwrap();
    for hidden in ["po-turn-", "endpoint", "token", "registration", FOLDER] {
        assert!(!rendered.contains(hidden));
    }
    assert!(load(&b).inspect("CNM").await.is_err());
    assert!(load(&b).inspect("Ding").await.unwrap().id.is_none());
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let rows = load(&b).list().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Ding");
    assert!(
        load(&b)
            .execute("CNM", "hostname", &mut vec![], &mut vec![])
            .await
            .is_err()
    );
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let old = load(&a);
    drop(first);
    assert!(
        old.execute("CNM", "hostname", &mut vec![], &mut vec![])
            .await
            .is_err()
    );
    assert_eq!(load(&a).list().await.unwrap().len(), 1);
    a.clear().unwrap();
    assert!(load(&a).list().await.unwrap().is_empty());
    assert_eq!(load(&b).list().await.unwrap().len(), 1);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    #[cfg(unix)]
    {
        let mut out = vec![];
        assert_eq!(
            load(&b)
                .execute("Ding", "printf good", &mut out, &mut vec![])
                .await
                .unwrap(),
            0
        );
        assert_eq!(out, b"good");
    }
}

#[test]
fn attached_devices_are_in_the_owner_json_only() {
    let id = uuid::Uuid::new_v4();
    let catalog = serde_json::json!({"devices":[{
        "id":uuid::Uuid::new_v4(),"name":"Mac","platform":"darwin","state":"active","online":false,
        "attachments":[{"id":id,"kind":"phone","name":"Pixel","adapter":"adb"}]
    }]});
    let device = crate::application::computers::parse_catalog(&catalog)
        .unwrap()
        .remove(0);
    let mut output = Vec::new();
    write_list(&[Listing::device(&device)], true, &mut output).unwrap();
    let rows: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(rows[0]["attachments"][0]["id"], serde_json::json!(id));
    assert_eq!(rows[0]["status"], "offline");
    let from_ipc: Listing = serde_json::from_value(rows[0].clone()).unwrap();
    assert!(from_ipc.attachments.is_none());
}
