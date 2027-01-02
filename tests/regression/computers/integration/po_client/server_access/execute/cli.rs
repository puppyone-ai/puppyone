use super::*;
use po_server_runtime::testing::{FOLDER, fake};

#[tokio::test]
async fn direct_execute_is_rejected_even_for_the_selected_alias() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let target = Target::apps(&device).unwrap();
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
        assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 2);
        assert!(cloud.tunnels.lock().unwrap().is_empty());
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
    let lease = Lease::open(servers, Target::apps(&device).unwrap(), "Mac".into())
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
async fn a_project_selection_cannot_turn_into_apps_access() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let old = Target::resolve(&device, FOLDER).unwrap();
    let result = Lease::open(servers, old, "Mac".into()).await;
    assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::PermissionDenied));
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[tokio::test]
async fn removing_a_computer_before_dispatch_prevents_a_tunnel() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let lease = Lease::open_checked(
        servers,
        Target::apps(&device).unwrap(),
        "CNM".into(),
        Some(Arc::new(|| Box::pin(async { false }))),
    )
    .await
    .unwrap();
    let dir = Path::new(&lease.reference.endpoint);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["apps", "CNM"].map(str::to_owned);
    assert_eq!(invoke(dir, &args, &mut out, &mut err).await.unwrap(), 125);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[tokio::test]
async fn chat_cli_lists_only_live_selections_and_never_borrows_another_chats_lease() {
    use crate::agent::contract::session_port::ComputerReferences;
    use session::Managed;
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let device = servers.catalog().await.unwrap().remove(0);
    let lease =
        |name: &str| Lease::open(servers.clone(), Target::apps(&device).unwrap(), name.into());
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
    assert!(load(&b).apps("CNM").await.is_err());
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let old = load(&a);
    drop(first);
    assert!(old.apps("CNM").await.is_err());
    assert_eq!(load(&a).list().await.unwrap().len(), 1);
    a.clear().unwrap();
    assert!(load(&a).list().await.unwrap().is_empty());
    assert_eq!(load(&b).list().await.unwrap().len(), 1);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    // The destination lacks Apps. Never fall back to a human service.
    assert!(load(&b).apps("Ding").await.is_err());
    assert!(
        cloud
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .all(|url| url.ends_with("/apps"))
    );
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
    assert_eq!(
        rows[0]["resources"]["devices"][0]["id"],
        serde_json::json!(id)
    );
    assert_eq!(rows[0]["status"], "offline");
    let from_ipc: Listing = serde_json::from_value(rows[0].clone()).unwrap();
    assert!(from_ipc.attachments.is_none());
}

#[tokio::test]
async fn private_directory_lists_phones_without_dialing_and_expires_with_chat() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let servers = ServerConnections::new(cloud.clone());
    let mut peer = servers.catalog().await.unwrap().remove(0);
    let phone = uuid::Uuid::new_v4();
    peer.attachments = Some(
        serde_json::from_value(serde_json::json!([
            {"id":phone,"kind":"phone","name":"Pixel","adapter":"adb"}
        ]))
        .unwrap(),
    );
    let mut other = peer.clone();
    other.id = uuid::Uuid::new_v4().to_string();
    other.attachments = None;
    other.online = false;
    let mut disabled = peer.clone();
    disabled.id = uuid::Uuid::new_v4().to_string();
    disabled.name = "Apps disabled".into();
    disabled.client_disabled = vec!["apps".into()];
    let mut cloud_vm = peer.clone();
    cloud_vm.id = "vm:hidden".into();
    let active = Arc::new(AtomicBool::new(true));
    let flag = active.clone();
    let lease = Lease::directory(
        Directory {
            servers,
            peers: vec![peer.clone(), other.clone(), disabled.clone(), cloud_vm],
        },
        Arc::new(move || {
            let ok = flag.load(Ordering::SeqCst);
            Box::pin(async move { ok })
        }),
    )
    .await
    .unwrap();
    let chat = ChatSession::new().unwrap();
    use crate::agent::contract::session_port::ComputerReferences;
    chat.bind(&ComputerReferences::Many(vec![lease.reference.clone()]))
        .unwrap();
    let ctx = Managed::load(chat.directory()).unwrap();
    assert_eq!(ctx.list().await.unwrap().len(), 3);
    assert!(
        ctx.apps(&disabled.id)
            .await
            .err()
            .unwrap()
            .contains("apps_unavailable")
    );
    let row = ctx.inspect(&peer.id).await.unwrap();
    assert_eq!(row.attachments.unwrap()[0].id.0, phone);
    assert!(
        ctx.inspect(&peer.name)
            .await
            .unwrap_err()
            .contains("ambiguous")
    );
    assert!(
        ctx.apps(&peer.name)
            .await
            .err()
            .unwrap()
            .contains("ambiguous")
    );
    assert!(ctx.apps(&other.id).await.err().unwrap().contains("offline"));
    assert!(ctx.apps("local").await.is_err());
    assert!(ctx.apps("unlisted").await.is_err());
    active.store(false, Ordering::SeqCst);
    assert!(ctx.list().await.is_err());
    assert!(ctx.apps(&peer.id).await.is_err());
    drop(lease);
    assert!(ctx.list().await.is_err());
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}
