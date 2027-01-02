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
    let entry = std::env::current_exe().unwrap();
    let skill = tmp.path().join("SKILL.md");
    fs::write(&skill, "# Native app").unwrap();
    let candidate = run(&[
        "register",
        "native",
        "1",
        entry.to_str().unwrap(),
        skill.to_str().unwrap(),
    ]);
    assert_eq!(candidate["origin"], "app");
    fs::write(
        root.join("profile.json"),
        json!({"native":candidate["sha256"]}).to_string(),
    )
    .unwrap();
    assert_eq!(run(&["reconcile"])[0]["status"], "installed");
    let installed = run(&["path", "native"]);
    let guide = std::path::Path::new(installed.as_str().unwrap()).with_extension("skill.md");
    assert_eq!(fs::read_to_string(guide).unwrap(), "# Native app");
}

#[cfg(unix)]
#[tokio::test]
async fn apps_run_native_streams_files_and_revocation_are_independent_of_exec() {
    use apps::Invocation;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("apps");
    let data = tmp.path().join("data");
    fs::create_dir_all(root.join("artifacts")).unwrap();
    fs::create_dir(&data).unwrap();
    fs::write(data.join("hello"), b"hi\0there").unwrap();
    std::os::unix::fs::symlink(&root, data.join("escape")).unwrap();
    let bytes = b"#!/bin/sh\nprintf '%s\\0' \"$@\"\ncat\nprintf 'stderr' >&2\nexit 17\n";
    let sha = format!("{:x}", Sha256::digest(bytes));
    fs::write(root.join("artifacts").join(&sha), bytes).unwrap();
    fs::write(root.join("registry.json"),json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"packages":[{"id":"apps","origin":"app","version":"1","sha256":sha}]}).to_string()).unwrap();
    let path = root.join("policy.json");
    let policy = json!({"account":ACCOUNT,"device":DEVICE,"grants":[
        {"caller":APPS_CALLER,"id":"apps","action":"install"},
        {"caller":APPS_CALLER,"id":"apps","action":"search"},
        {"caller":APPS_CALLER,"id":"apps","action":"run"},
        {"caller":APPS_CALLER,"id":"files","action":"run","root":data,"operation":"read"},
        {"caller":APPS_CALLER,"id":"files","action":"run","root":data,"operation":"write"},
        {"caller":APPS_CALLER,"id":"files","action":"describe"},
        {"caller":APPS_CALLER,"id":"files","action":"skill"},
        {"caller":APPS_CALLER,"id":"files","action":"disable"},
        {"caller":APPS_CALLER,"id":"files","action":"enable"}
    ]});
    fs::write(&path, policy.to_string()).unwrap();
    let mut cloud = fake(tmp.path().to_owned());
    Arc::get_mut(&mut cloud)
        .unwrap()
        .enable_apps(puppyone_server::modules().apps.unwrap(), tmp.path());
    let servers = ServerConnections::new(cloud.clone());
    let devices = remote_commands::directory(&servers).await.unwrap();
    let connect = || apps::connect(&servers, &devices, DEVICE);
    let call = |action, id: &str| Request {
        action,
        id: Some(id.into()),
    };
    let cmd = |id: &str, args: &[&str]| Invocation {
        id: id.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let mut out = vec![];
    let mut err = vec![];
    let session = || async { connect().await.unwrap() };
    assert!(
        matches!(session().await.request(&call(Action::Search,"app")).await.unwrap(),Response::List(rows) if rows.len()==1&&rows[0].version.is_none())
    );
    session()
        .await
        .request(&call(Action::Install, "apps"))
        .await
        .unwrap();
    let mut req = cmd("apps", &["", "--json", "--", "-c", "a b", "$(false);*"]);
    req.interactive = true;
    let input = vec![0xfe; 128 * 1024 + 1];
    let code = session()
        .await
        .run(req, input.as_slice(), &mut out, &mut err)
        .await
        .unwrap();
    assert_eq!(code, 17);
    assert_eq!(
        out,
        [
            b"\0--json\0--\0-c\0a b\0$(false);*\0".as_slice(),
            input.as_slice()
        ]
        .concat()
    );
    assert_eq!(err, b"stderr");
    out.clear();
    fs::hard_link(&path, data.join("outside-link")).unwrap();
    // The Server can refuse this target before the Client finishes uploading.
    // The terminal error must win over a simultaneous write-side disconnect.
    let mut refused = cmd("files", &["write", "/outside-link"]);
    refused.interactive = true;
    let prior = fs::read(&path).unwrap();
    let payload = vec![0x65; 192 * 1024];
    let denial = session()
        .await
        .run(refused, payload.as_slice(), &mut out, &mut err)
        .await
        .unwrap_err();
    assert_eq!(denial.code, "permission_denied");
    assert_eq!(fs::read(&path).unwrap(), prior);
    for (id, args, code) in [
        ("files", vec!["cat", "outside-link"], "permission_denied"),
        ("files", vec!["rm", "hello"], "permission_denied"),
        (
            "files",
            vec!["cat", "../apps/policy.json"],
            "permission_denied",
        ),
        (
            "files",
            vec!["cat", "escape/policy.json"],
            "permission_denied",
        ),
        ("execute", vec!["pwd"], "permission_denied"),
    ] {
        assert_eq!(
            session()
                .await
                .run(cmd(id, &args), tokio::io::empty(), &mut out, &mut err)
                .await
                .unwrap_err()
                .code,
            code
        )
    }
    assert!(
        matches!(session().await.request(&call(Action::Skill,"files")).await.unwrap(),Response::Guide{skill,..} if skill.contains("cat"))
    );
    assert!(
        matches!(session().await.request(&call(Action::Describe,"files")).await.unwrap(),Response::Description{operations,..} if operations.iter().any(|op|op=="read"))
    );
    let read = cmd("files", &["cat", "/hello"]);
    assert_eq!(
        session()
            .await
            .run(read.clone(), tokio::io::empty(), &mut out, &mut err)
            .await
            .unwrap(),
        0
    );
    assert_eq!(out, b"hi\0there");
    let mut write = cmd("files", &["write", "/hello"]);
    write.interactive = true;
    session()
        .await
        .run(write, b"changed".as_slice(), &mut out, &mut err)
        .await
        .unwrap();
    assert_eq!(fs::read(data.join("hello")).unwrap(), b"changed");
    session()
        .await
        .request(&call(Action::Disable, "files"))
        .await
        .unwrap();
    assert_eq!(
        session()
            .await
            .run(read.clone(), tokio::io::empty(), &mut out, &mut err)
            .await
            .unwrap_err()
            .code,
        "app_disabled"
    );
    session()
        .await
        .request(&call(Action::Enable, "files"))
        .await
        .unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(
        session()
            .await
            .run(read, tokio::io::empty(), &mut out, &mut err)
            .await
            .unwrap_err()
            .code,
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

#[cfg(unix)]
#[tokio::test]
async fn chat_uses_separate_grants_and_dropping_lease_cancels_a_running_app() {
    use po_client::server_access::execute::{
        Target,
        cli::{Lease, Managed},
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("apps");
    fs::create_dir_all(&root).unwrap();
    let binding = format!("chat/{APPS_CALLER}");
    let policy = json!({"account":ACCOUNT,"device":DEVICE,"grants":[
        {"caller":APPS_CALLER,"id":"files","action":"inspect"},
        {"caller":binding,"id":"execute","action":"inspect"},
        {"caller":binding,"id":"execute","action":"run"}
    ]});
    fs::write(root.join("policy.json"), policy.to_string()).unwrap();
    let mut cloud = fake(tmp.path().to_owned());
    Arc::get_mut(&mut cloud)
        .unwrap()
        .enable_apps(puppyone_server::modules().apps.unwrap(), tmp.path());
    let servers = ServerConnections::new(cloud.clone());
    let devices = remote_commands::directory(&servers).await.unwrap();
    let lease = Lease::open(
        servers.clone(),
        Target::apps(&devices[0]).unwrap(),
        "Studio".into(),
    )
    .await
    .unwrap();
    let managed = Managed::from_lease(&lease);
    let inspect = |id: &str| Request {
        action: Action::Inspect,
        id: Some(id.into()),
    };
    assert!(managed.apps("other").await.is_err());
    assert_eq!(
        managed
            .apps("Studio")
            .await
            .unwrap()
            .request(&inspect("files"))
            .await
            .unwrap_err()
            .code,
        "permission_denied"
    );
    managed
        .apps("Studio")
        .await
        .unwrap()
        .request(&inspect("execute"))
        .await
        .unwrap();
    assert_eq!(
        apps::request(&servers, &devices, DEVICE, &inspect("execute"))
            .await
            .unwrap_err()
            .code,
        "permission_denied"
    );
    let channel = managed.apps("Studio").await.unwrap();
    let task = tokio::spawn(async move {
        let req = apps::Invocation {
            id: "execute".into(),
            args: vec!["echo ready > ready; sleep 2; echo late > late".into()],
            ..Default::default()
        };
        channel
            .run(req, tokio::io::empty(), &mut vec![], &mut vec![])
            .await
    });
    use std::time::Duration;
    tokio::time::timeout(Duration::from_secs(8), async {
        while !root.join("work/ready").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await
        }
    })
    .await
    .unwrap();
    drop(lease);
    assert!(task.await.unwrap().unwrap_err().outcome_unknown);
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert!(!root.join("work/late").exists());
    assert!(managed.apps("Studio").await.is_err());
    assert!(
        cloud
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .all(|u| u.ends_with("/apps"))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn tty_and_background_runs_have_bounded_lifetimes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("apps");
    fs::create_dir_all(&root).unwrap();
    let policy = json!({"account":ACCOUNT,"device":DEVICE,"grants":[
        {"caller":APPS_CALLER,"id":"execute","action":"run","detach":true}
    ]});
    fs::write(root.join("policy.json"), policy.to_string()).unwrap();
    let mut cloud = fake(tmp.path().to_owned());
    Arc::get_mut(&mut cloud)
        .unwrap()
        .enable_apps(puppyone_server::modules().apps.unwrap(), tmp.path());
    let servers = ServerConnections::new(cloud);
    let devices = remote_commands::directory(&servers).await.unwrap();
    let session = || apps::connect(&servers, &devices, DEVICE);
    let mut run = apps::Invocation {
        id: "execute".into(),
        tty: true,
        args: vec!["test -t 1 && printf terminal".into()],
        timeout_ms: Some(5000),
        ..Default::default()
    };
    let mut out = vec![];
    let mut err = vec![];
    // Even an immediate exit must deliver all PTY bytes before the exit frame.
    for _ in 0..8 {
        out.clear();
        let status = session()
            .await
            .unwrap()
            .run(run.clone(), tokio::io::empty(), &mut out, &mut err)
            .await
            .unwrap();
        assert_eq!(status, 0);
        assert_eq!(out, b"terminal");
    }
    run.tty = false;
    run.detach = true;
    run.args = vec!["sleep 10".into()];
    let mut ticket = vec![];
    let code = session()
        .await
        .unwrap()
        .run(run.clone(), tokio::io::empty(), &mut ticket, &mut err)
        .await
        .unwrap();
    assert_eq!(code, 0);
    let row: serde_json::Value = serde_json::from_slice(&ticket).unwrap();
    let id = row["run_id"].as_str().unwrap();
    let request = |action| Request {
        action,
        id: Some(id.to_string()),
    };
    let lookup = |action| async move {
        session()
            .await
            .unwrap()
            .request(&request(action))
            .await
            .unwrap()
    };
    assert!(matches!(lookup(Action::Status).await,Response::Job{status,..} if status=="running"));
    lookup(Action::Cancel).await;
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    assert!(matches!(lookup(Action::Status).await,Response::Job{status,..} if status=="cancelled"));
    run.detach = false;
    run.timeout_ms = Some(80);
    assert_eq!(
        session()
            .await
            .unwrap()
            .run(run, tokio::io::empty(), &mut vec![], &mut err)
            .await
            .unwrap_err()
            .code,
        "timeout"
    );
}

#[test]
fn local_policy_is_separate_and_never_implies_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let factory = puppyone_server::modules().apps.unwrap();
    let handler = factory(tmp.path(), "local", "local").unwrap();
    let inspect = Request {
        action: Action::Inspect,
        id: Some("execute".into()),
    };
    let state = handler.handle("local", inspect.clone()).unwrap();
    assert!(matches!(state,Response::Inspect(app) if app.enabled&&!app.callable));
    assert!(handler.handle(APPS_CALLER, inspect).is_err());
    let mut req = apps::Invocation {
        id: "execute".into(),
        args: vec!["pwd".into()],
        ..Default::default()
    };
    assert!(handler.prepare("local", &req).is_err());
    let folder = tmp.path().join("approved");
    fs::create_dir(&folder).unwrap();
    let grants = json!({"grants":[
        {"caller":"local","id":"execute","action":"run","workdir":folder,"env":["LANG"]},
        {"caller":"local","id":"files","action":"run","operation":"read","root":tmp.path()}
    ]});
    fs::write(tmp.path().join("apps/local.json"), grants.to_string()).unwrap();
    assert!(factory(tmp.path(), ACCOUNT, DEVICE).is_none());
    req.workdir = Some(tmp.path().display().to_string());
    assert!(handler.prepare("local", &req).is_err());
    req.workdir = Some(folder.display().to_string());
    req.env.insert("LANG".into(), "C".into());
    assert!(handler.prepare("local", &req).is_ok());
    req.env.insert("PATH".into(), "/".into());
    assert!(handler.prepare("local", &req).is_err());
    let read = apps::Invocation {
        id: "files".into(),
        args: vec!["cat".into(), "apps/local.json".into()],
        ..Default::default()
    };
    assert!(handler.prepare("local", &read).is_err());
}

#[tokio::test]
async fn unpinned_chat_can_request_and_revoke_only_one_files_operation_over_apps() {
    use apps::access::{Decision, Direction, Edit};
    use po_client::server_access::apps::managed::{Directory, Lease, Managed};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("allowed");
    fs::create_dir(&base).unwrap();
    fs::write(base.join("hello"), b"hello").unwrap();
    let create = puppyone_server::modules().apps.unwrap();
    assert!(create(dir.path(), ACCOUNT, DEVICE).is_none());
    let owner = create(dir.path(), "local", "local").unwrap();
    let edit = |revision, edit| owner.access(ACCOUNT, DEVICE, revision, edit).unwrap();
    let state = edit(0, Edit::Requests(true));
    assert!(state.requests);
    assert!(
        owner
            .access(ACCOUNT, DEVICE, 0, Edit::Requests(false))
            .is_err()
    );
    let mut cloud = fake(dir.path().to_owned());
    Arc::get_mut(&mut cloud)
        .unwrap()
        .enable_apps(create, dir.path());
    let servers = ServerConnections::new(cloud.clone());
    let peers = servers.catalog().await.unwrap();
    let lease = Lease::directory(
        Directory {
            servers: servers.clone(),
            peers: peers.clone(),
        },
        Arc::new(|| Box::pin(async { true })),
    )
    .await
    .unwrap();
    let ctx = Managed::from_lease(&lease);
    assert_eq!(ctx.list().await.unwrap()[0].id.as_deref(), Some(DEVICE));
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    let read = apps::Invocation {
        id: "files".into(),
        args: vec!["cat".into(), "hello".into()],
        ..Default::default()
    };
    let run = |req: apps::Invocation| {
        let ctx = &ctx;
        async move {
            let mut out = Vec::new();
            ctx.apps(DEVICE)
                .await
                .unwrap()
                .run(req, tokio::io::empty(), &mut out, &mut vec![])
                .await
                .map(|_| out)
        }
    };
    for _ in 0..2 {
        assert_eq!(
            run(read.clone()).await.unwrap_err().code,
            "approval_required"
        );
    }
    let state = edit(0, Edit::Read);
    assert_eq!(state.rules.len(), 1);
    let rule = &state.rules[0];
    assert!(rule.chat);
    assert_eq!(rule.source.to_string(), APPS_CALLER);
    assert_eq!(rule.operation.as_deref(), Some("read"));
    assert!(!serde_json::to_string(rule).unwrap().contains("hello"));
    let source = rule.source;
    let decide = |key, decision| Edit::Decide {
        key,
        decision,
        root: Some(base.clone()),
    };
    let state = edit(state.revision, decide(rule.key, Decision::Once));
    let mut changed = read.clone();
    changed.args[1] = "other".into();
    assert_eq!(run(changed).await.unwrap_err().code, "permission_denied");
    assert_eq!(run(read.clone()).await.unwrap(), b"hello");
    assert_eq!(
        run(read.clone()).await.unwrap_err().code,
        "approval_required"
    );
    let state = edit(state.revision + 1, Edit::Read);
    assert_eq!(state.rules.len(), 1);
    let state = edit(state.revision, decide(state.rules[0].key, Decision::Always));
    assert_eq!(run(read.clone()).await.unwrap(), b"hello");
    let state = edit(state.revision, Edit::Requests(false));
    let target = create(dir.path(), ACCOUNT, DEVICE).unwrap();
    assert!(target.access(ACCOUNT, DEVICE, 0, Edit::Read).is_err());
    assert!(target.prepare(APPS_CALLER, &read).is_err());
    let active = target
        .prepare(&format!("chat/{APPS_CALLER}"), &read)
        .unwrap();
    assert!((active.current)());
    let shell = apps::Invocation {
        id: "execute".into(),
        args: vec!["echo forbidden".into()],
        ..Default::default()
    };
    assert_eq!(run(shell).await.unwrap_err().code, "permission_denied");
    let change = |direction| Edit::Computer { source, direction };
    let state = edit(state.revision, change(Direction::Block));
    assert!(!(active.current)());
    assert_eq!(
        run(read.clone()).await.unwrap_err().code,
        "permission_denied"
    );
    let state = edit(state.revision, change(Direction::Apps));
    assert_eq!(run(read.clone()).await.unwrap(), b"hello");
    let state = edit(
        state.revision,
        Edit::Enabled {
            app: "files".into(),
            enabled: false,
        },
    );
    assert_eq!(run(read.clone()).await.unwrap_err().code, "app_disabled");
    let state = edit(
        state.revision,
        Edit::Enabled {
            app: "files".into(),
            enabled: true,
        },
    );
    let state = edit(
        state.revision,
        Edit::Forget {
            key: state.rules[0].key,
        },
    );
    assert!(state.rules.is_empty());
    assert_eq!(run(read).await.unwrap_err().code, "permission_denied");
    assert!(
        cloud
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .all(|u| u.ends_with("/apps"))
    );
}

#[test]
fn direction_and_app_decisions_compose_without_extending_provisioned_grants() {
    use apps::access::{Decision, Direction, Edit};
    let dir = tempfile::tempdir().unwrap();
    let create = puppyone_server::modules().apps.unwrap();
    let owner = create(dir.path(), "local", "local").unwrap();
    let edit = |revision, edit| owner.access(ACCOUNT, DEVICE, revision, edit).unwrap();
    let state = edit(0, Edit::Requests(true));
    let target = create(dir.path(), ACCOUNT, DEVICE).unwrap();
    fs::write(
        dir.path().join("apps/policy.json"),
        json!({"account":ACCOUNT,"device":DEVICE,"grants":[
            {"caller":APPS_CALLER,"id":"files","action":"inspect"},
            {"caller":APPS_CALLER,"id":"execute","action":"inspect"}
        ]})
        .to_string(),
    )
    .unwrap();
    let inspect = |id: &str| {
        target.handle(
            APPS_CALLER,
            Request {
                action: Action::Inspect,
                id: Some(id.into()),
            },
        )
    };
    let source = APPS_CALLER.parse().unwrap();
    let direction = |direction| Edit::Computer { source, direction };
    edit(state.revision, direction(Direction::Ask));
    assert!(!target.may_control_jobs(APPS_CALLER));
    assert_eq!(inspect("files").unwrap_err().code(), "approval_required");
    let state = edit(0, Edit::Read);
    assert_eq!(state.rules.len(), 1);
    let key = state.rules[0].key;
    let decide = |decision| Edit::Decide {
        key,
        decision,
        root: None,
    };
    assert!(
        owner
            .access(ACCOUNT, DEVICE, state.revision, decide(Decision::Always))
            .is_err()
    );
    let state = edit(state.revision, decide(Decision::Deny));
    let state = edit(state.revision, direction(Direction::Apps));
    assert!(target.may_control_jobs(APPS_CALLER));
    assert_eq!(inspect("files").unwrap_err().code(), "permission_denied");
    assert!(inspect("execute").is_ok());
    let state = edit(state.revision, Edit::Forget { key });
    assert!(inspect("files").is_ok());
    let state = edit(state.revision, direction(Direction::Block));
    assert_eq!(inspect("execute").unwrap_err().code(), "permission_denied");
    let list = Request {
        action: Action::List,
        id: None,
    };
    let chat = format!("chat/{APPS_CALLER}");
    assert_eq!(
        target.handle(&chat, list.clone()).unwrap_err().code(),
        "permission_denied"
    );
    edit(state.revision, direction(Direction::Apps));
    assert_eq!(
        target.handle(&chat, list.clone()).unwrap_err().code(),
        "approval_required"
    );
    let state = edit(0, Edit::Read);
    let key = state.rules[0].key;
    edit(
        state.revision,
        Edit::Decide {
            key,
            decision: Decision::Once,
            root: None,
        },
    );
    assert!(matches!(target.handle(&chat,list.clone()),Ok(Response::List(rows)) if rows.len()>=2));
    assert_eq!(
        target.handle(&chat, list).unwrap_err().code(),
        "approval_required"
    );
    assert!(
        owner
            .access(ACCOUNT, DEVICE, 0, Edit::Read)
            .unwrap()
            .rules
            .iter()
            .all(|r| r.key != key)
    );
    let other = "acbdaf01-9607-4658-8725-a5395e40ac74";
    assert!(edit(0, Edit::Read).device.to_string() == DEVICE);
    assert!(
        owner
            .access(ACCOUNT, other, 0, Edit::Read)
            .unwrap()
            .rules
            .is_empty()
    );
    fs::write(dir.path().join("apps/policy.json"), "{bad policy").unwrap();
    assert_eq!(inspect("files").unwrap_err().code(), "permission_denied");
}
