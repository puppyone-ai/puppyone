//! Folders on the owner's other computers: listed under those computers,
//! opened here through the Cloud's tunnel (an in-memory one, ending at a
//! real SSH server), named by their computer in the Header, and run on
//! that computer.
use super::*;
use crate::features::computers::Tool;
use po_client::server_access::connections::{ServerConnections, runtime};
use po_server_runtime::testing::fake;
use core::prelude::v1::test;

/// A saved choice cannot override a closed release gate, even when running
/// this suite in a developer build with sharing available by default.
#[gpui::test]
fn a_saved_choice_cannot_open_other_computers_past_the_release_gate(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(cloud_project_responder());
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, _| {
            p.state.experimental.cloud_workspace = true;
            p.state.automatic_computer_access = true;
        });
    });
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    view.update(cx, |s, cx| {
        assert!(crate::features::flags::account_available(cx));
        assert_eq!(
            crate::features::flags::personal_computers_available(cx),
            po_client::server_access::AVAILABLE
        );
        crate::features::flags::close_personal_computers_rollout(cx);
        assert!(!crate::features::flags::personal_computers_available(cx));
        assert!(s.prefs.store.read(cx).state.automatic_computer_access);
        let build = crate::features::build_info::executable_identity();
        assert_eq!(build["personalComputersEnabled"], po_client::server_access::AVAILABLE);
        assert_eq!(build["personalComputersEnabled"], option_env!("PUPPYONE_HOST_DEVICES_ENABLED") == Some("1"));
        let report = crate::features::build_info::diagnostics(cx);
        let (_, discovery) = report.rsplit_once("\nComputer discovery ").unwrap();
        let details: serde_json::Value = serde_json::from_str(discovery).unwrap();
        assert_eq!(details["personalDirectoryAvailable"], false);
        assert_eq!(details["personalComputers"], true);
        assert_eq!(details["deploymentSource"], "published");
        assert_eq!(details["signedIn"], true);
        let api = details["apiOrigin"].as_str().unwrap();
        assert!(!api.contains('@') && !api.contains("/api/v1") && !api.contains('?'));
        assert!(!discovery.contains("token") && !discovery.contains("email"));
    });
    cx.update(|_, cx| crate::features::flags::open_personal_computers_rollout(cx));
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.automatic_computer_access = false);
        assert!(crate::features::flags::personal_computers_available(cx));
    });
}

#[gpui::test]
fn selecting_a_read_only_windows_computer_switches_files_without_starting_chat(
    cx: &mut TestAppContext,
) {
    use po_server_runtime::testing::{ACCOUNT, DEVICE, FOLDER};
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|_, cx| crate::features::flags::open_personal_computers_rollout(cx));
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(cloud_project_responder());
    po_client::cloud_access::account::relogin(&broker, ACCOUNT);
    view.update(cx, |s, cx| {
        s.session
            .project
            .update(cx, |p, _| p.record.fixture = false);
        s.prefs.store.update(cx, |p, _| {
            p.state.experimental.left_sidebar_layout =
                crate::features::settings::LeftSidebarLayout::ComputerGrid;
            p.state.experimental.cloud_workspace = false;
            p.state.automatic_computer_access = false;
        });
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    let id = DEVICE;
    let heading = "agent-sidebar-grid-machine-0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
    draw(cx);
    assert!(cx.debug_bounds(heading).is_none());

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("from-windows.txt"), "example").unwrap();
    let servers = ServerConnections::new(fake(root));
    let devices = po_client::application::computers::parse_catalog(&serde_json::json!({
        "devices": [{
            "id": id, "name": "Office PC", "platform": "windows", "online": true,
            "state": "active", "folders": [{
                "id": FOLDER, "name": "notes",
                "state": "active", "capabilities": ["folder.read"]
            }]
        }, {
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "state": "active",
            "name": "New Mac", "online": true, "folders": []
        }, {
            "id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "state": "active",
            "name": "Offline", "online": false, "folders": [{
                "id": FOLDER, "name": "notes", "state": "active", "capabilities": ["folder.read"]
            }]
        }]
    }))
    .unwrap();
    cx.update(|_, cx| {
        crate::features::computers::global(cx).update(cx, |c, cx| c.install(servers, devices, cx))
    });
    cx.run_until_parked();
    draw(cx);
    // Keep all fixture computers visible while testing navigation.
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.begin_drag(
                crate::app::panes::Side::Start,
                point(px(p.explorer().width), px(100.)),
                cx,
            );
            p.move_drag(point(px(380.), px(100.)), cx);
            p.end_drag(true, cx);
        })
    });
    draw(cx);
    // Registered peers remain selectable without a path or an online lease.
    for registered in [
        "agent-sidebar-grid-machine-aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        "agent-sidebar-grid-machine-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
    ] {
        assert!(cx.debug_bounds(registered).is_some(), "{registered}");
    }
    let tile = cx.debug_bounds(heading).expect("shared computer in grid");
    // Check the pending frame before a fast in-process provider can complete.
    // An explicit project open still owns the window. A sidebar switch does not.
    view.update(cx, |s, cx| {
        s.session.project.update(cx, |p, cx| {
            p.open_device(DEVICE, FOLDER, cx).unwrap();
            assert!(p.opening(cx) && !p.silent_opening(cx));
            p.cancel_workspace_opening(cx);
            assert!(!p.opening(cx));
            p.open_device_silently(DEVICE, FOLDER, cx).unwrap();
            assert!(p.opening(cx) && p.silent_opening(cx));
            p.cancel_superseded(
                &po_client::application::computers::WorkspaceTarget::Cloud("other".into()),
                cx,
            );
            assert!(!p.opening(cx) && !p.silent_opening(cx));
        });
    });
    let (original, bench, revision) = view.read_with(cx, |s, cx| {
        (
            s.agent.sessions.read(cx).shown().unwrap().to_owned(),
            s.agent.bench.entity_id(),
            s.active_context(cx).generation(),
        )
    });
    cx.simulate_click(tile.center(), Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |s, cx| {
        assert!(
            s.active_context(cx).matches_remote(DEVICE, FOLDER),
            "active target after click: {:?}, error: {:?}",
            s.active_context(cx),
            s.files(cx).error
        );
    });
    settle_cloud(&view, cx, "remote files", &|s, cx| {
        assert!(s.files(cx).error.is_none(), "{:?}", s.files(cx).error);
        !s.files(cx).busy()
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        let sessions = s.agent.sessions.read(cx);
        assert!(sessions.remote_chat_folder(id, cx).is_none());
        assert_eq!(sessions.shown(), None);
        assert_eq!(sessions.context().card(), None);
        assert!(!sessions.context().is_current(revision));
        assert_eq!(
            sessions.active_machine(),
            crate::app::sessions::Machine::remote(id)
        );
        assert!(!sessions.chat_visible(cx));
        let badge = s.sidebar.read(cx).active_computer_badge(None, false, cx);
        assert_eq!(badge.key, format!("remote:{id}"));
        assert_eq!(badge.identity.name.as_deref(), Some("Office PC"));
        assert!(s.active_context(cx).matches_remote(DEVICE, FOLDER));
        assert!(s.is_agent_view(cx));
        let explorer = s.explorer.session.read(cx);
        let workspace = explorer.workspace().expect("right sidebar workspace");
        assert!(workspace.matches_remote(DEVICE, FOLDER));
        assert!(!explorer.capabilities().write);
        let files = workspace.list(std::path::Path::new("")).unwrap();
        assert_eq!(files[0].name, "from-windows.txt");
    });
    let os = cx
        .debug_bounds("agent-sidebar-rail-header-os-0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f")
        .expect("A Windows computer keeps its system mark in file-only mode");
    let title = cx.debug_bounds("agent-sidebar-rail-header-title").unwrap();
    assert!(os.right() < title.left());
    assert!(cx.debug_bounds("ade-workspace-notice").is_some());
    command(&view, cx, Command::NewThread);
    view.update_in(cx, |s, w, cx| {
        assert!(s.agent.sessions.read(cx).shown().is_none());
        // Even a delayed event emitted by the previous card must not rebind files.
        s.sessions_event(
            &crate::app::sessions::SessionsEvent::Activated {
                generation: revision,
            },
            w,
            cx,
        );
        assert!(s.active_context(cx).matches_remote(DEVICE, FOLDER));
        s.agent.live.override_for_test(Some(|input| {
            use po_ui_templates::ui::prelude::*;
            assert_eq!(input.sessions().count(), 0);
            row().size_full().child(input.workbench().flex_1())
        }));
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("ade-workspace-notice").is_some());
    view.update(cx, |s, cx| {
        s.agent.live.override_for_test(None);
        cx.notify();
    });
    draw(cx);
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    cx.simulate_click(local.center(), Modifiers::none());
    settle_cloud(&view, cx, "local files", &|s, cx| {
        s.workspace_root(cx).is_some()
    });
    draw(cx);
    assert!(cx.debug_bounds("ade-workspace-notice").is_none());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.bench.entity_id(), bench);
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(original.as_str()));
        assert!(!s.active_context(cx).is_current(revision));
        assert!(
            s.explorer
                .session
                .read(cx)
                .workspace()
                .unwrap()
                .local_root()
                .is_some()
        );
    });
}

#[gpui::test]
fn another_computers_folder_opens_here_and_runs_there(cx: &mut TestAppContext) {
    check_remote_folder(cx, false);
}

#[gpui::test]
fn afterglow_remote_tools_keep_capabilities_and_do_not_restart_the_terminal(
    cx: &mut TestAppContext,
) {
    check_remote_folder(cx, true);
}

fn open_remote_fixture(cx: &mut TestAppContext) -> (
    tempfile::TempDir,
    Entity<Shell>,
    &mut VisualTestContext,
    po_client::cloud_access::catalog::RemoteFolder,
) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let (view, cx) = setup(cx);
    cx.update(|_, cx| crate::features::flags::open_personal_computers_rollout(cx));
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(cloud_project_responder());
    // Accounts are IDs, as the Cloud issues them.
    po_client::cloud_access::account::relogin(&broker, po_server_runtime::testing::ACCOUNT);
    view.update(cx, |s, cx| {
        s.session
            .project
            .update(cx, |p, _| p.record.fixture = false);
        s.prefs.store.update(cx, |p, _| {
            p.state.experimental.cloud_workspace = true;
            p.state.automatic_computer_access = true;
        });
    });
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    let servers = ServerConnections::new(fake(root.clone()));
    let devices = runtime().block_on(servers.catalog()).unwrap();
    cx.update(|_, cx| {
        crate::features::computers::global(cx).update(cx, |c, cx| c.install(servers, devices, cx))
    });
    command(&view, cx, Command::Home);
    // Listed with its computer, among my other computers.
    let item = |s: &Shell, cx: &App| {
        let home = s.home.read(cx);
        home.project_groups_now(home.visible_projects(cx), cx)
            .into_iter()
            .find(|g| g.id == crate::app::home::groups::GroupId::OtherComputers)
            .and_then(|g| g.items.into_iter().find(|i| i.remote.is_some()))
    };
    settle_cloud(&view, cx, "the other computer's folder", &|s, cx| {
        item(s, cx).is_some()
    });
    let remote = view.read_with(cx, |s, cx| item(s, cx).unwrap());
    assert_eq!(remote.label, "notes");
    let folder = remote.remote.clone().unwrap();
    assert_eq!(
        (folder.computer_name.as_str(), folder.writable),
        ("Studio Mac", true)
    );
    view.update(cx, |s, cx| {
        s.open_device(&folder.device, &folder.folder, cx)
    });
    settle_cloud(&view, cx, "the folder", &|s, cx| {
        s.session.project.read(cx).device(cx).is_some() && !s.files(cx).busy()
    });
    (temp, view, cx, folder)
}

fn check_remote_folder(cx: &mut TestAppContext, custom: bool) {
    let (_temp, view, cx, folder) = open_remote_fixture(cx);
    // Its files, named by their computer.
    let names = view.read_with(cx, |s, cx| {
        s.files(cx)
            .workspace
            .as_ref()
            .unwrap()
            .list(std::path::Path::new(""))
            .unwrap()
            .into_iter()
            .map(|n| n.name)
            .collect::<Vec<_>>()
    });
    assert_eq!(names, ["note.md"]);
    view.read_with(cx, |s, cx| {
        assert!(s.hosted_project(cx).is_none());
        let menu = s.cloud.read(cx).place_menu(&[], cx).unwrap();
        assert_eq!(menu.place, crate::app::machine_place::Place::Computer);
        assert_eq!(menu.address.unwrap().full, "Studio Mac");
        assert_eq!(
            menu.detail.as_deref(),
            Some(crate::localization::t("hosts.catalog.editable"))
        );
        assert_eq!(
            s.context.computer_tools.read(cx).tools(),
            [Tool::Terminal, Tool::Git]
        );
    });
    if custom {
        command(
            &view,
            cx,
            Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
        );
        use_afterglow(&view, cx, true);
    }
    // Changes, from that computer's Git.
    view.update_in(cx, |s, w, cx| {
        s.sidebar
            .update(cx, |sb, cx| sb.toggle_computer_tool(Tool::Git, w, cx))
    });
    settle_cloud(&view, cx, "the Changes", &|s, cx| {
        s.context.computer_tools.read(cx).status().is_some()
    });
    view.read_with(cx, |s, cx| {
        let tools = s.context.computer_tools.read(cx);
        assert!(!tools.status().unwrap().is_repo);
        assert!(s.sidebar.read(cx).shows_computer_tool(Tool::Git, cx));
    });
    // A terminal there: what it prints comes back here.
    view.update_in(cx, |s, w, cx| {
        s.sidebar
            .update(cx, |sb, cx| sb.toggle_computer_tool(Tool::Terminal, w, cx))
    });
    settle_cloud(&view, cx, "the terminal", &|s, cx| {
        s.context
            .computer_tools
            .read(cx)
            .session(Tool::Terminal)
            .is_some_and(|(_, running)| running)
    });
    let terminal = view.read_with(cx, |s, cx| {
        s.context
            .computer_tools
            .read(cx)
            .session(Tool::Terminal)
            .unwrap()
            .0
    });
    if custom {
        draw(cx);
        assert!(cx.debug_bounds("host-tools").is_some());
        view.read_with(cx, |s, cx| {
            assert!(s.context.computer_tools.read(cx).drawer_skin.is_some())
        });
        use_afterglow(&view, cx, false);
        let original_id = terminal.entity_id();
        view.read_with(cx, |s, cx| {
            let tools = s.context.computer_tools.read(cx);
            assert!(tools.drawer_skin.is_none());
            assert_eq!(
                tools.session(Tool::Terminal).unwrap().0.entity_id(),
                original_id
            );
        });
    }
    let command_text = if crate::platform::os::Os::current() == crate::platform::os::Os::Windows {
        "set /a 40+2\r\n"
    } else {
        "echo $((40 + 2))\n"
    };
    terminal.read_with(cx, |t, _| t.type_text(command_text));
    settle_cloud(&view, cx, "the terminal's output", &|_, cx| {
        terminal.read(cx).screen_text().contains("42")
    });
    // A second, identically named folder may allow Agent. A new chat must
    // never leave the folder shown by the file tree just to get permission.
    cx.update(|_, cx| {
        use po_client::server_access::protocol::Capability;
        let catalog = crate::features::computers::global(cx);
        catalog.update(cx, |c, cx| {
            let mut devices = c.devices().to_vec();
            let mut sibling = devices[0].folders[0].clone();
            sibling.id = "9f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f".into();
            sibling.capabilities.push(Capability::Agent);
            devices[0].folders.push(sibling);
            c.install(c.servers().unwrap(), devices, cx);
        });
    });
    view.read_with(cx, |s, cx| {
        let sessions = s.agent.sessions.read(cx);
        assert_eq!(
            sessions.selected_remote_folder(&folder.device).as_deref(),
            Some(folder.folder.as_str())
        );
        assert!(sessions.remote_chat_folder(&folder.device, cx).is_none());
        let catalog = crate::features::computers::current(cx).unwrap();
        assert!(catalog.remote_agent_for(&folder.device, None).is_some());
        assert!(
            catalog
                .remote_folder_for("another-device", Some(&folder.folder))
                .is_none()
        );
    });
    if !custom {
        command(&view, cx, Command::NewThread);
        view.read_with(cx, |s, cx| assert!(!s.is_agent_view(cx)));
        command(&view, cx, Command::Escape);
    }
    // Grant Agent on the selected folder, then put its sibling first.
    cx.update(|_, cx| {
        crate::features::computers::global(cx).update(cx, |c, cx| {
            let mut devices = c.devices().to_vec();
            devices[0].folders[0]
                .capabilities
                .push(po_client::server_access::protocol::Capability::Agent);
            devices[0].folders.swap(0, 1);
            c.install(c.servers().unwrap(), devices, cx);
        });
    });
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent
                .sessions
                .read(cx)
                .remote_chat_folder(&folder.device, cx)
                .as_deref(),
            Some(folder.folder.as_str())
        );
    });
    if !custom {
        command(&view, cx, Command::NewThread);
        view.read_with(cx, |s, cx| {
            let sessions = s.agent.sessions.read(cx);
            let id = sessions
                .shown()
                .expect("the remote tab stays bound to its shared folder");
            let card = sessions.library().card(id).unwrap();
            assert_eq!(
                card.sessions[0].remote_device.as_deref(),
                Some(folder.device.as_str())
            );
            assert_eq!(
                card.sessions[0].remote_folder.as_deref(),
                Some(folder.folder.as_str())
            );
        });
    }
    // A revoked recent cannot inherit a sibling's grant or reopen as writable.
    cx.update(|_, cx| {
        crate::features::computers::global(cx).update(cx, |c, cx| {
            let mut devices = c.devices().to_vec();
            devices[0].folders.remove(1);
            c.install(c.servers().unwrap(), devices, cx);
        });
    });
    view.update(cx, |s, cx| {
        assert!(
            crate::features::computers::current(cx)
                .unwrap()
                .tools_target(&folder)
                .is_none()
        );
        assert!(s.context.computer_tools.read(cx).tools().is_empty());
        assert!(!s.agent.sessions.read(cx).chat_visible(cx));
        assert!(s.explorer.session.read(cx).workspace().is_none());
        assert!(s.explorer.session.read(cx).tree().roots.is_empty());
        assert!(
            s.context
                .computer_tools
                .read(cx)
                .session(Tool::Terminal)
                .is_none()
        );
        assert!(
            s.session
                .project
                .update(cx, |p, cx| p.open_device(
                    &folder.device,
                    &folder.folder,
                    cx
                ))
                .is_err()
        );
        assert!(
            s.agent
                .sessions
                .read(cx)
                .remote_chat_folder(&folder.device, cx)
                .is_none()
        );
    });
    // New Thread entered ADE. Revocation leaves its access notice visible;
    // even a late Home request cannot cover it or reopen the revoked folder.
    command(&view, cx, Command::Home);
    view.read_with(cx, |s, cx| {
        assert!(s.is_agent_view(cx));
        assert!(!s.home_visible(cx));
        assert!(s.session.project.read(cx).device(cx).is_none());
    });
    assert!(cx.debug_bounds("ade-workspace-notice").is_some());
    assert!(cx.debug_bounds("home-arc-dock").is_none());
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    view.read_with(cx, |s, cx| assert!(s.home_visible(cx)));
}

/// The device side of the Cloud, unreachable: sharing waits to connect.
struct Offline;
impl po_server_runtime::connector::Gateway for Offline {
    fn challenge(
        &self,
        _: &str,
        _: serde_json::Value,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<serde_json::Value, po_server_runtime::connector::Refused>,
    > {
        Box::pin(async { Err(Default::default()) })
    }
    fn connect(
        &self,
        _: url::Url,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<Box<dyn po_client::cloud_access::gateway::Socket>, String>,
    > {
        Box::pin(async { Err("offline".into()) })
    }
    fn authorities(&self) -> futures_util::future::BoxFuture<'static, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn deployment(&self) -> &str {
        "http://127.0.0.1:18080/api/v1"
    }
}

const USER: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";

/// This computer's own Server, in this process on its control socket, for a
/// signed-in fixture account whose Cloud records every request in `asked`.
struct TestServer {
    host: std::sync::Arc<po_server_runtime::service::ServerService>,
    asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Signs the fixture account in again.
    sign_in_again: Box<dyn Fn()>,
    temp: tempfile::TempDir,
    _shutdown: tokio::sync::mpsc::UnboundedReceiver<()>,
}
fn test_server<'a>(
    cx: &'a mut TestAppContext,
    remember: &[&str],
    sandbox: Option<po_server_runtime::process_channel::Mechanism>,
) -> (Entity<Shell>, &'a mut VisualTestContext, TestServer) {
    server_with_authority(cx, remember, sandbox, false)
}

fn server_with_authority<'a>(
    cx: &'a mut TestAppContext,
    remember: &[&str],
    sandbox: Option<po_server_runtime::process_channel::Mechanism>,
    personal: bool,
) -> (Entity<Shell>, &'a mut VisualTestContext, TestServer) {
    use po_server_runtime::{control, service::ServerService};
    use po_client::server_access::identity::{KeyStore, MemoryKeys};
    let temp = tempfile::tempdir().unwrap();
    let folders: Vec<_> = remember
        .iter()
        .map(|name| {
            let folder = crate::platform::paths::canonical_user_path(temp.path()).unwrap().join(name);
            std::fs::create_dir(&folder).unwrap();
            folder
        })
        .collect();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    // The Cloud's view: the folder this computer registered, at its revision.
    let registered = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let profile = std::sync::Mutex::new(None::<String>);
    let responder: po_client::cloud_access::account::Responder = std::sync::Arc::new(move |request| {
        let path = request.path.clone();
        seen.lock()
            .unwrap()
            .push(format!("{} {path}", request.method));
        Ok(if path == "/hosts/devices" {
            let body = request.body.as_ref().unwrap();
            if let Some(identity) = body.get("identity") {
                let id = identity["device_id"].as_str().unwrap();
                assert_ne!(id, DEVICE);
                *profile.lock().unwrap() = Some(id.to_owned());
                serde_json::json!({"device_id": id, "registration_id": DEVICE})
            } else {
                assert!(!personal || body.get("refresh").is_some());
                serde_json::json!({"device_id": DEVICE})
            }
        } else if path.ends_with("/folders") {
            let id = request.body.as_ref().unwrap()["folder_id"].clone();
            *registered.lock().unwrap() = id.as_str().map(str::to_owned);
            serde_json::json!({"folder_id": id})
        } else if path == "/hosts" {
            let folders: Vec<_> = registered
                .lock()
                .unwrap()
                .iter()
                .map(|id| {
                    serde_json::json!({"id": id, "name": "notes", "state": "active",
                        "revision": 1, "capabilities": ["folder.read"]})
                })
                .collect();
            let id = profile.lock().unwrap().clone().unwrap_or_else(|| DEVICE.to_owned());
            serde_json::json!({"devices": [{"id": DEVICE, "registration_id":DEVICE, "device_id":id,
                "name": "This Mac", "online": true,
                "state": "active", "folders": folders}]})
        } else {
            serde_json::json!({})
        })
    });
    let (view, cx) = setup(cx);
    cx.update(|_, cx| crate::features::flags::open_personal_computers_rollout(cx));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    po_client::cloud_access::account::relogin(&broker, USER);
    let kept = broker.clone();
    view.update(cx, |s, cx| {
        s.session
            .project
            .update(cx, |p, _| p.record.fixture = false);
        s.prefs.store.update(cx, |p, _| {
            p.state.experimental.cloud_workspace = true;
            p.state.automatic_computer_access = true;
            for folder in &folders {
                p.state.remember_project(folder, 1);
            }
        });
    });
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    // This computer's Server, in this process.
    let dir = temp.path().join("host-service");
    let keys = std::sync::Arc::new(MemoryKeys::default());
    struct Same(std::sync::Arc<MemoryKeys>);
    impl KeyStore for Same {
        fn put(&self, i: &str, s: &[u8]) -> Result<(), String> {
            self.0.put(i, s)
        }
        fn get(&self, i: &str) -> Result<Option<Vec<u8>>, String> {
            self.0.get(i)
        }
        fn delete(&self, i: &str) -> Result<(), String> {
            self.0.delete(i)
        }
    }
    let service = if personal {
        po_server_runtime::testing::personal_server
    } else {
        ServerService::new
    };
    let host = service(
        dir.clone(),
        vec![],
        "0.4.0",
        Some(std::sync::Arc::new(|_: &str| {
            std::sync::Arc::new(Offline)
                as std::sync::Arc<dyn po_server_runtime::connector::Gateway>
        })),
        std::sync::Arc::new(move || Box::new(Same(keys.clone())) as Box<dyn KeyStore>),
        sandbox,
    );
    let (stop, shutdown) = tokio::sync::mpsc::unbounded_channel();
    runtime().spawn(control::serve(dir.clone(), host.clone(), stop));
    while !control::paths(&dir).1.exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cx.update(|_, cx| {
        crate::features::computers::local_server(cx).update(cx, |l, _| l.use_dir(dir.clone()))
    });
    (
        view,
        cx,
        TestServer {
            host,
            asked,
            sign_in_again: Box::new(move || po_client::cloud_access::account::sign_in_again(&kept, USER)),
            temp,
            _shutdown: shutdown,
        },
    )
}

#[gpui::test]
fn restoring_sign_in_announces_this_mac_once_without_ever_sharing_a_path(cx: &mut TestAppContext) {
    let (view, cx, here) = server_with_authority(cx, &[], None, true);
    // The fixture Server starts after sign-in. Repeat the normal preference
    // notification to trigger the same startup path as a restored account.
    view.update(cx, |s, cx| s.prefs.store.update(cx, |_, cx| cx.notify()));
    settle_cloud(&view, cx, "machine registration", &|_, cx| {
        crate::features::computers::read(cx).and_then(|c| c.this_device()) == Some(DEVICE)
    });
    view.read_with(cx, |_, cx| {
        let link = crate::features::computers::read_link(cx).unwrap();
        assert_eq!(
            link.status
                .as_ref()
                .unwrap()
                .registered
                .as_ref()
                .unwrap()
                .account_id,
            USER
        );
        assert!(link.status.as_ref().unwrap().active.is_none());
        let catalog = crate::features::computers::read(cx).unwrap();
        assert_eq!(catalog.this_device(), Some(DEVICE));
        assert!(catalog.others().next().is_none());
    });
    (here.sign_in_again)();
    cx.run_until_parked();
    assert!(here.host.status()["folders"].as_array().unwrap().is_empty());
    let asked = here.asked.lock().unwrap();
    assert_eq!(
        asked.iter().filter(|r| *r == "POST /hosts/devices").count(),
        1
    );
    assert!(!asked.iter().any(|r| r.contains("/folders")));
}

#[gpui::test]
fn personal_path_upgrades_a_read_only_registration_without_a_sandbox(cx: &mut TestAppContext) {
    check_owner_path(cx, true);
}

#[gpui::test]
fn sharing_a_personal_path_once_enables_editing_and_agent(cx: &mut TestAppContext) {
    check_owner_path(cx, false);
}

fn check_owner_path(cx: &mut TestAppContext, legacy: bool) {
    let (view, cx, here) = server_with_authority(cx, &["notes"], None, true);
    let root = crate::platform::paths::canonical_user_path(here.temp.path())
        .unwrap()
        .join("notes");
    view.update_in(cx, |s, w, cx| {
        s.cloud
            .update(cx, |c, cx| c.request_device_sharing(root.clone(), w, cx))
    });
    settle_cloud(&view, cx, "personal desktop", &|_, cx| {
        crate::features::computers::read_link(cx)
            .and_then(|l| l.status.as_ref())
            .is_some_and(|s| s.owner_paths())
    });
    if legacy {
        cx.update(|_, cx| {
            crate::features::computers::local_server(cx).update(cx, |l, cx| {
                l.share(root.clone(), false, cx, |_, result, _| {
                    result.unwrap();
                });
            });
        });
    } else {
        view.update(cx, |s, cx| {
            s.cloud.update(cx, |c, cx| {
                c.sharing_press("share", cx);
                c.sharing_press("allow", cx);
            });
        });
    }
    settle_cloud(&view, cx, "owner access on this path", &|_, cx| {
        crate::features::computers::read_link(cx)
            .and_then(|l| l.status.as_ref()?.folders.first())
            .is_some_and(|f| {
                f.root_path == root
                    && f.writable
                    && f.execution.agent
                    && !f.execution.terminal
                    && !f.execution.git
            })
    });
    let asked = here.asked.lock().unwrap();
    assert_eq!(asked.iter().filter(|r| r.starts_with("PATCH ")).count(), 1);
}

/// Opening a folder here to my other computers: asked first, registered
/// through this computer's own host (in this process, on its control
/// socket), remembered with the folder, widened only after another yes,
/// and stopped after one more.
#[gpui::test]
fn a_folder_here_opens_to_my_other_computers_after_i_allow_it(cx: &mut TestAppContext) {
    // Only the advertised grant is exercised. This fixture never runs a command.
    let sandbox = po_server_runtime::process_channel::Mechanism::Seatbelt("unused-sandbox".into());
    check_sharing(cx, Some(sandbox));
}

#[gpui::test]
fn writable_sharing_continues_to_this_project_without_granting_agent(cx: &mut TestAppContext) {
    use po_server_runtime::registry::Execution;
    let sandbox = po_server_runtime::process_channel::Mechanism::Seatbelt("unused-sandbox".into());
    let (view, cx, here) = test_server(cx, &["notes"], Some(sandbox));
    let root = crate::platform::paths::canonical_user_path(here.temp.path())
        .unwrap()
        .join("notes");
    view.update_in(cx, |s, w, cx| {
        s.cloud.update(cx, |c, cx| c.request_device_sharing(root.clone(), w, cx))
    });
    settle_cloud(&view, cx, "host", &|_, cx| {
        crate::features::computers::read_link(cx).is_some_and(|l| l.status.is_some())
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| {
            c.sharing_set(true, Execution::default(), cx);
            c.sharing_press("share", cx);
            c.sharing_press("allow", cx);
        });
    });
    settle_cloud(&view, cx, "permissions for the new share", &|s, cx| {
        s.cloud.read(cx).sharing_state() == Some((false, None))
            && crate::features::computers::read_link(cx)
                .and_then(|l| l.status.as_ref()?.folders.first())
                .is_some_and(|f| f.root_path == root && f.writable && f.execution == Execution::default())
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| {
            c.sharing_set(true, Execution { agent: true, ..Default::default() }, cx);
            assert!(c.sharing_state().unwrap().0, "execution requires a separate confirmation");
        })
    });
    assert!(!here.asked.lock().unwrap().iter().any(|r| r.starts_with("PATCH ")));
}

#[gpui::test]
fn a_file_only_server_refuses_terminal_access_without_closing_the_dialog(cx: &mut TestAppContext) {
    check_sharing(cx, None);
}

fn check_sharing(
    cx: &mut TestAppContext,
    sandbox: Option<po_server_runtime::process_channel::Mechanism>,
) {
    use po_server_runtime::registry::Execution;
    let supports_terminal = sandbox.is_some();
    let (view, cx, here) = test_server(cx, &["notes"], sandbox);
    let TestServer {
        host,
        asked,
        sign_in_again,
        temp,
        _shutdown,
    } = here;
    let folder = crate::platform::paths::canonical_user_path(temp.path()).unwrap().join("notes");
    // Asked, then answered under another sign-in: nothing is shared and
    // the question goes.
    view.update_in(cx, |s, w, cx| {
        s.cloud
            .update(cx, |c, cx| c.request_device_sharing(folder.clone(), w, cx))
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("share", cx))
    });
    let before = cx.update(|_, cx| {
        crate::features::cloud::account::broker_and_binding(cx)
            .unwrap()
            .1
            .epoch
    });
    sign_in_again();
    settle_cloud(&view, cx, "the new sign-in", &|_, cx| {
        crate::features::cloud::account::broker_and_binding(cx)
            .is_some_and(|(_, b)| b.epoch > before)
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("allow", cx))
    });
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).sharing_state().is_none());
        assert!(
            !s.cloud
                .read(cx)
                .dialog_open(crate::app::dialogs::DialogKey::ComputerSharing, cx)
        );
    });
    assert!(
        !asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.ends_with("/folders"))
    );
    // From the Homepage: "Open on my other computers".
    view.update_in(cx, |s, w, cx| {
        s.cloud
            .update(cx, |c, cx| c.request_device_sharing(folder.clone(), w, cx))
    });
    settle_cloud(&view, cx, "the host", &|_, cx| {
        crate::features::computers::read_link(cx).is_some_and(|l| l.status.is_some())
    });
    view.read_with(cx, |s, cx| {
        assert!(
            s.cloud
                .read(cx)
                .dialog_open(crate::app::dialogs::DialogKey::ComputerSharing, cx)
        )
    });
    // Asked first; then registered, without its path.
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("share", cx))
    });
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).sharing_state().unwrap().0, "asked first")
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("allow", cx))
    });
    let shared = |s: &Shell, cx: &App| {
        s.prefs
            .store
            .read(cx)
            .state
            .recent_projects
            .iter()
            .find(|p| p.path == folder)
            .and_then(|p| p.shared_folder_id.clone())
    };
    settle_cloud(&view, cx, "the share", &|s, cx| {
        shared(s, cx).is_some()
            && crate::features::computers::read_link(cx)
                .and_then(|l| l.status.as_ref())
                .is_some_and(|st| st.folders.len() == 1)
    });
    let id = view.read_with(cx, |s, cx| shared(s, cx).unwrap());
    view.read_with(cx, |s, cx| {
        assert!(
            s.cloud.read(cx).sharing_state().is_none(),
            "the dialog closed"
        );
        let home = s.home.read(cx);
        let path = folder.to_string_lossy();
        let item = home
            .project_items(cx)
            .into_iter()
            .find(|i| i.local_path.as_deref() == Some(path.as_ref()))
            .unwrap();
        let audience = home.audience_of_id(&item.id, cx).unwrap();
        assert!(audience.devices.unwrap().on);
    });
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a == &format!("POST /hosts/devices/{DEVICE}/folders"))
    );
    // Editing, then a terminal: each asked before it widens.
    view.update_in(cx, |s, w, cx| {
        s.cloud.update(cx, |c, cx| {
            c.device_settings(id.clone(), &folder, false, w, cx)
        })
    });
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.sharing_set(true, Execution::default(), cx))
    });
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).sharing_state().unwrap().0, "asked first")
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("allow", cx))
    });
    let folder_now = |cx: &App| {
        crate::features::computers::read_link(cx)
            .and_then(|l| l.status.as_ref())
            .and_then(|s| s.folders.first().cloned())
    };
    settle_cloud(&view, cx, "editing", &|_, cx| {
        folder_now(cx).is_some_and(|f| f.writable)
    });
    let terminal = Execution {
        terminal: true,
        ..Default::default()
    };
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.sharing_set(true, terminal, cx))
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("allow", cx))
    });
    if supports_terminal {
        settle_cloud(&view, cx, "the terminal", &|_, cx| {
            folder_now(cx).is_some_and(|f| f.execution.terminal)
        });
    } else {
        view.read_with(cx, |s, cx| {
            let (asking, error) = s.cloud.read(cx).sharing_state().unwrap();
            assert!(!asking);
            assert_eq!(
                error.as_deref(),
                Some(crate::localization::t("hosts.folder.denied"))
            );
            assert!(!folder_now(cx).unwrap().execution.terminal);
        });
    }
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("PATCH "))
    );
    // Each change is for the folder as the Cloud has it: its revision.
    assert!(asked.lock().unwrap().iter().any(|a| a == "GET /hosts"));
    // Stopping, after one more yes: no longer offered, no longer marked.
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("stop", cx))
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, cx| c.sharing_press("allow", cx))
    });
    settle_cloud(&view, cx, "the stop", &|s, cx| {
        shared(s, cx).is_none() && folder_now(cx).is_none()
    });
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("DELETE "))
    );
    host.dispose();
}

/// `withdraws only a share whose folder has gone from disk, once its
/// project was found elsewhere` (`hostIpc.test.mjs`): two folders shared;
/// one moves away and is found at its new place. Only its share goes, the
/// Cloud is told, and nobody is asked.
#[gpui::test]
fn only_a_share_whose_folder_has_gone_is_withdrawn_once_found_elsewhere(cx: &mut TestAppContext) {
    let (view, cx, here) = test_server(cx, &["Ambassadors", "Notes"], None);
    let root = crate::platform::paths::canonical_user_path(here.temp.path()).unwrap();
    let (moved, kept) = (root.join("Ambassadors"), root.join("Notes"));
    let link = cx.update(|_, cx| crate::features::computers::local_server(cx));
    link.update(cx, |l, cx| l.ensure(true, cx));
    settle_cloud(&view, cx, "the host", &|_, cx| {
        crate::features::computers::read_link(cx).is_some_and(|l| l.status.is_some())
    });
    for folder in [&moved, &kept] {
        link.update(cx, |l, cx| l.share(folder.clone(), false, cx, |_, _, _| {}));
    }
    // The screen sees shared folders by name only; their paths stay here.
    let shared = |cx: &App| {
        let mut names: Vec<String> = crate::features::computers::read_link(cx)
            .and_then(|l| l.status.as_ref())
            .map(|s| s.folders.iter().map(|f| f.name.clone()).collect())
            .unwrap_or_default();
        names.sort();
        names
    };
    settle_cloud(&view, cx, "two shares", &|_, cx| {
        shared(cx) == ["Ambassadors", "Notes"]
    });
    let retire = |cx: &mut VisualTestContext, root: std::path::PathBuf| {
        let retired = std::sync::Arc::new(std::sync::Mutex::new(None));
        let seen = retired.clone();
        link.update(cx, |l, cx| {
            l.retire_at_missing_root(root, cx, move |_, n, _| *seen.lock().unwrap() = Some(n))
        });
        settle_cloud(&view, cx, "the withdrawal", &|_, _| {
            retired.lock().unwrap().is_some()
        });
        retired.lock().unwrap().unwrap()
    };
    // A folder still on disk is never withdrawn this way, whatever asks.
    assert_eq!(retire(cx, kept.clone()), 0);
    assert_eq!(retire(cx, "relative/path".into()), 0);
    // Moved away and found at its new place: Relocate withdraws it.
    let to = root.join("Ambassadors moved");
    std::fs::rename(&moved, &to).unwrap();
    view.update(cx, |s, cx| {
        s.home
            .update(cx, |h, cx| h.relocate_folder(moved.clone(), to.clone(), cx))
    });
    settle_cloud(&view, cx, "the moved folder's share withdrawn", &|_, cx| {
        shared(cx) == ["Notes"]
    });
    // The Cloud is told too, so the owner's other computers stop listing it.
    let deletes = here
        .asked
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.starts_with("DELETE "))
        .count();
    assert_eq!(deletes, 1);
    // Narrowing only: nobody was asked.
    view.read_with(cx, |s, cx| {
        assert!(s.cloud.read(cx).sharing_state().is_none());
        assert!(
            !s.cloud
                .read(cx)
                .dialog_open(crate::app::dialogs::DialogKey::ComputerSharing, cx)
        );
    });
    here.host.dispose();
}

#[gpui::test]
fn transfer_remote_download_and_upload_use_the_native_choices_without_changing_workspace(
    cx: &mut TestAppContext,
) {
    let (temp, view, cx, folder) = open_remote_fixture(cx);
    let root = temp.path();

    use crate::app::transfer::Action;
    let local = tempfile::tempdir().unwrap();
    let destination = local.path().join("chosen-name.txt");
    let input = local.path().join("binary.bin");
    std::fs::write(&input, [0xff, 0, 13, 10]).unwrap();
    let start = |action, path: &str, cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| {
            let id = s
                .explorer
                .session
                .read(cx)
                .workspace()
                .unwrap()
                .resource_id(std::path::Path::new(path))
                .unwrap();
            s.explorer_event(&explorer::ExplorerEvent::Transfer(action, id), w, cx);
        });
        cx.run_until_parked();
    };
    start(Action::Download, "note.md", cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(destination.clone()));
    settle_cloud(&view, cx, "download", &|_, _| destination.exists());
    assert_eq!(std::fs::read(&destination).unwrap(), b"hello");
    start(Action::Upload, "", cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![input.clone()])
    });
    settle_cloud(&view, cx, "uploaded file listed", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .find(std::path::Path::new("binary.bin"))
            .is_some()
    });
    assert_eq!(
        std::fs::read(root.join("binary.bin")).unwrap(),
        [0xff, 0, 13, 10]
    );
    assert_eq!(std::fs::read(root.join("note.md")).unwrap(), b"hello");
    let tree = local.path().join("Album");
    std::fs::create_dir_all(tree.join("2026/empty")).unwrap();
    std::fs::write(tree.join("2026/photo.bin"), [255, 0, 1]).unwrap();
    start(Action::UploadFolder, "", cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![tree.clone()])
    });
    settle_cloud(&view, cx, "uploaded tree listed", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .find(std::path::Path::new("Album"))
            .is_some()
    });
    assert!(root.join("Album/2026/empty").is_dir());
    let saved = local.path().join("Saved");
    std::fs::create_dir(&saved).unwrap();
    start(Action::Download, "Album", cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
    settle_cloud(&view, cx, "saved tree", &|_, _| {
        saved.join("Album/2026/empty").is_dir()
    });
    assert_eq!(
        std::fs::read(saved.join("Album/2026/photo.bin")).unwrap(),
        [255, 0, 1]
    );
    // The upload and a cross-computer move use the same picker, while the
    // original document and the current workspace stay selected.
    let moved = local.path().join("moved");
    std::fs::create_dir(&moved).unwrap();
    start(Action::Move, "binary.bin", cx);
    draw(cx);
    let local_row = cx
        .debug_bounds("transfer-location-0")
        .expect("local computer");
    cx.simulate_click(local_row.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![moved.clone()])
    });
    settle_cloud(&view, cx, "source removed", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .find(std::path::Path::new("binary.bin"))
            .is_none()
            && !root.join("binary.bin").exists()
    });
    assert_eq!(
        std::fs::read(moved.join("binary.bin")).unwrap(),
        [0xff, 0, 13, 10]
    );
    view.read_with(cx, |s, cx| {
        assert!(
            s.explorer
                .session
                .read(cx)
                .workspace()
                .unwrap()
                .matches_remote(&folder.device, &folder.folder)
        );
    });
}

#[gpui::test]
fn transfer_move_from_local_to_another_computers_subfolder(cx: &mut TestAppContext) {
    use crate::app::transfer::Action;
    let (remote, view, cx, folder) = open_remote_fixture(cx);
    std::fs::create_dir(remote.path().join("Inbox")).unwrap();
    // Multiple virtualised rows make a stale scroll offset or a row/column
    // mapping mistake visible when switching layouts.
    for i in 0..40 {
        std::fs::create_dir(remote.path().join(format!("Z-{i:02}"))).unwrap();
    }
    let drawer_mode = view.read_with(cx, |s, cx| s.prefs.store.read(cx).state.ade_files_view);
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("one.txt"), "hello").unwrap();
    std::fs::create_dir_all(root.join("tree/empty")).unwrap();
    std::fs::write(root.join("tree/two.txt"), "world").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "local source listed", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
            && s.explorer
                .session
                .read(cx)
                .tree()
                .find(std::path::Path::new("tree"))
                .is_some()
    });
    for path in ["one.txt", "tree"] {
        view.update_in(cx, |s, w, cx| {
            let id = s
                .explorer
                .session
                .read(cx)
                .workspace()
                .unwrap()
                .resource_id(std::path::Path::new(path))
                .unwrap();
            s.explorer_event(&explorer::ExplorerEvent::Transfer(Action::Move, id), w, cx);
        });
        let index = view
            .read_with(cx, |s, cx| {
                s.transfers.read(cx).test_destination(&folder.folder)
            })
            .expect("remote machine missing");
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            draw(cx);
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            cx.simulate_click(bounds.center(), Modifiers::none());
            cx.run_until_parked();
        };
        click(
            cx,
            [
                "transfer-location-0",
                "transfer-location-1",
                "transfer-location-2",
                "transfer-location-3",
            ][index],
        );
        settle_cloud(&view, cx, "remote destination opened", &|s, cx| {
            s.transfers.read(cx).test_destination("").is_some()
        });
        draw(cx);
        assert_eq!(
            cx.debug_bounds("transfer-grid").is_some(),
            drawer_mode == crate::features::settings::AdeFilesView::Grid
        );
        click(cx, "transfer-view-grid");
        draw(cx);
        let tile = cx.debug_bounds("transfer-location-0").unwrap();
        let next = cx.debug_bounds("transfer-location-1").unwrap();
        assert_eq!(tile.top(), next.top());
        assert!(tile.right() <= next.left());
        let body = cx.debug_bounds("transfer-grid").unwrap();
        assert!(body.contains(&tile.center()));
        cx.simulate_event(ScrollWheelEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), -body.size.height * 2.)),
            ..Default::default()
        });
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("transfer-location-0").is_none());
        click(cx, "transfer-view-list");
        draw(cx);
        let first = cx.debug_bounds("transfer-location-0").unwrap();
        let second = cx.debug_bounds("transfer-location-1").unwrap();
        assert_eq!(first.left(), second.left());
        assert!(first.bottom() <= second.top());
        assert!(first.size.width > tile.size.width);
        if path == "tree" {
            click(cx, "transfer-view-grid");
        }
        click(cx, "transfer-location-0");
        settle_cloud(&view, cx, "remote subfolder opened", &|s, cx| {
            s.transfers.read(cx).test_destination("Inbox").is_some()
        });
        click(cx, "transfer-back");
        settle_cloud(&view, cx, "back to the destination root", &|s, cx| {
            s.transfers.read(cx).test_destination("").is_some()
        });
        click(cx, "transfer-forward");
        settle_cloud(&view, cx, "forward to Inbox", &|s, cx| {
            s.transfers.read(cx).test_destination("Inbox").is_some()
        });
        view.read_with(cx, |s, cx| {
            assert_eq!(s.prefs.store.read(cx).state.ade_files_view, drawer_mode);
            assert_eq!(s.workspace_root(cx).as_deref(), Some(root.as_path()));
        });
        click(cx, "transfer-confirm");
        settle_cloud(&view, cx, "local original removed", &|s, cx| {
            !root.join(path).exists()
                && s.explorer
                    .session
                    .read(cx)
                    .tree()
                    .find(std::path::Path::new(path))
                    .is_none()
        });
    }
    assert_eq!(
        std::fs::read(remote.path().join("Inbox/one.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(
        std::fs::read(remote.path().join("Inbox/tree/two.txt")).unwrap(),
        b"world"
    );
    assert!(remote.path().join("Inbox/tree/empty").is_dir());
}

#[gpui::test]
fn transfer_confirm_keeps_cloud_destination_live_through_the_write(cx: &mut TestAppContext) {
    use crate::app::transfer::Action;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let writes = Arc::new(AtomicUsize::new(0));
    let calls = writes.clone();
    let base = cloud_project_responder();
    let (view, cx, local) = linked_checkout(
        cx,
        with_catalog(Arc::new(move |request| {
            if request.path.ends_with("/workbench/file") && request.method == http::Method::PUT {
                let body = request.body.as_ref().unwrap();
                assert_eq!(body["path"], "local.md");
                assert_eq!(
                    body["content_base64"],
                    cloud_file(b"# Local\n")["content_base64"]
                );
                assert!(body["expected_revision"].is_null());
                calls.fetch_add(1, Ordering::SeqCst);
                return Ok(
                    serde_json::json!({"revision":cloud_file(b"# Local\n")["revision"],"size":8}),
                );
            }
            base(request)
        })),
    );
    command(&view, cx, Command::Home);
    settle_cloud(&view, cx, "Cloud catalog", &|s, cx| {
        !s.cloud
            .read(cx)
            .catalog
            .read(cx)
            .visible_projects(cx)
            .is_empty()
    });
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(local.root.clone())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "local checkout", &|s, cx| {
        !s.on_home(cx)
            && s.explorer
                .session
                .read(cx)
                .tree()
                .find(std::path::Path::new("local.md"))
                .is_some()
    });
    view.update_in(cx, |s, w, cx| {
        let id = s
            .explorer
            .session
            .read(cx)
            .workspace()
            .unwrap()
            .resource_id(std::path::Path::new("local.md"))
            .unwrap();
        s.explorer_event(&explorer::ExplorerEvent::Transfer(Action::Move, id), w, cx);
    });
    draw(cx);
    let row = cx
        .debug_bounds("transfer-location-1")
        .expect("Cloud destination");
    cx.simulate_click(row.center(), Modifiers::none());
    settle_cloud(&view, cx, "Cloud root opened", &|s, cx| {
        s.transfers.read(cx).test_destination("").is_some()
    });
    let button = cx.debug_bounds("transfer-confirm").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    settle_cloud(&view, cx, "move finished", &|s, cx| {
        s.transfers.read(cx).idle() || !local.root.join("local.md").exists()
    });
    assert_eq!(
        writes.load(Ordering::SeqCst),
        1,
        "destination must survive picker dismissal"
    );
    assert!(!local.root.join("local.md").exists());
}
