//! Three independent Server endpoints. Each window selects the other two from
//! the real sidebar. Both channels cross the same in-memory gateway and SSH.
use super::*;
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, MachineCapabilities, ProviderCapability, SessionPortError,
    SessionSummary, SubmitTurn,
};
use po_client::{
    server_access::{
        agent_session::{
            Channel1Handler,
            protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response},
        },
        ServerError,
        protocol::Capability,
        connections::ServerConnections,
    },
    cloud_access::gateway::{AccessGateway, Socket, TunnelTarget},
    application::computers::parse_catalog,
};
use po_server_runtime::{
    files::{Folders, Grant},
    testing::{ACCOUNT, Fake, fake_computer},
};
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::sync::Arc;

const REGISTRATIONS: [&str; 3] = [
    "dddd0000-0000-4111-8111-000000000001",
    "dddd0000-0000-4111-8111-000000000002",
    "dddd0000-0000-4111-8111-000000000003",
];
const DEVICES: [&str; 3] = [
    "aaaa0000-0000-4111-8111-000000000001",
    "aaaa0000-0000-4111-8111-000000000002",
    "aaaa0000-0000-4111-8111-000000000003",
];
const PROJECTS: [&str; 3] = [
    "bbbb0000-0000-4111-8111-000000000001",
    "bbbb0000-0000-4111-8111-000000000002",
    "bbbb0000-0000-4111-8111-000000000003",
];
const NOTES: &str = "eeee0000-0000-4111-8111-000000000003";

struct Computer {
    index: usize,
    root: std::path::PathBuf,
    turns: std::sync::Mutex<Vec<SubmitTurn>>,
    history: std::sync::Mutex<Vec<SessionSummary>>,
    no_agents: std::sync::atomic::AtomicBool,
    unsupported: std::sync::atomic::AtomicBool,
    denied: std::sync::atomic::AtomicBool,
    project_changes: tokio::sync::watch::Sender<i64>,
    flat_reads: std::sync::atomic::AtomicUsize,
    changes: tokio::sync::watch::Sender<u64>,
    catalog_reads: std::sync::atomic::AtomicUsize,
}

impl Folders for Computer {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        let capabilities = if folder == PROJECTS[self.index] {
            vec![Capability::Read, Capability::Write, Capability::Agent]
        } else if self.index == 2 && folder == NOTES {
            vec![Capability::Read]
        } else {
            return None;
        };
        Some(Grant {
            root: self.root.join(folder),
            active: true,
            capabilities,
        })
    }
}

impl Channel1Handler for Computer {
    fn project_changes(&self, _: Option<&std::path::Path>) -> Option<tokio::sync::watch::Receiver<i64>> {
        Some(self.project_changes.subscribe())
    }

    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        Some(self.changes.subscribe())
    }

    fn handle_with_root(
        &self,
        folder: &str,
        root: Option<std::path::PathBuf>,
        req: Request,
    ) -> Result<Response, SessionPortError> {
        if matches!(
            req,
            Request::Capabilities {
                catalog: Some(_),
                ..
            }
        ) {
            self.catalog_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(match req {
            Request::Capabilities { .. }
                if self.no_agents.load(std::sync::atomic::Ordering::SeqCst) =>
            {
                Response::Capabilities {
                    capabilities: MachineCapabilities::remote_computer(vec![]),
                }
            }
            Request::Capabilities { .. } => Response::Capabilities {
                capabilities: MachineCapabilities::remote_computer(vec![
                    ProviderCapability::from_catalog("first", "First", None, vec![], vec![]),
                    ProviderCapability::from_catalog(
                        format!("on-{}", self.index),
                        "Other agent",
                        None,
                        vec!["small".into(), format!("large-{}", self.index)],
                        vec!["review".into()],
                    ),
                ]),
            },
            Request::ProjectDirectory { .. } if self.denied.load(std::sync::atomic::Ordering::SeqCst) => {
                return Err(SessionPortError::permission_denied("revoked"));
            }
            Request::ProjectDirectory { .. } if self.unsupported.load(std::sync::atomic::Ordering::SeqCst) => {
                return Err(SessionPortError::unsupported("unknown operation"));
            }
            Request::ProjectDirectory { offset: 0, .. }
                if self.index == 0 && !self.history.lock().unwrap().is_empty() =>
            {
                use po_contracts::agent::contract::chat_directory::{
                    ChatProject, ProjectDirectory, ProjectKind,
                };
                assert_eq!(folder, PROJECTS[0]);
                Response::Projects {
                    directory: ProjectDirectory {
                        revision: "one".into(),
                        projects: vec![
                            ChatProject {
                                id: "code".into(),
                                name: "Studio".into(),
                                kind: ProjectKind::Workspace,
                            },
                            ChatProject {
                                id: "desk".into(),
                                name: "Studio".into(),
                                kind: ProjectKind::Custom,
                            },
                            ChatProject {
                                id: "home".into(),
                                name: String::new(),
                                kind: ProjectKind::Chats,
                            },
                        ],
                        sessions: self.history.lock().unwrap().clone(),
                    },
                    next: 0,
                }
            }
            Request::ProjectDirectory { offset: 0, .. } => {
                use po_contracts::agent::contract::chat_directory::{ChatProject, ProjectDirectory, ProjectKind};
                assert_eq!(folder, PROJECTS[self.index], "never list a files-only folder");
                let mut sessions = self.history.lock().unwrap().clone();
                let mut directory = if self.index == 2 && !sessions.is_empty() {
                    for s in &mut sessions { s.project_id = Some("home".into()); }
                    ProjectDirectory {
                        projects: vec![ChatProject { id: "home".into(), name: String::new(), kind: ProjectKind::Chats }],
                        sessions, ..Default::default()
                    }
                } else {
                    ProjectDirectory::single_folder(sessions)
                };
                directory.revision = "one".into();
                Response::Projects { directory, next: 0 }
            }
            Request::ListSessions { .. } => {
                self.flat_reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Response::Sessions { sessions: self.history.lock().unwrap().clone() }
            }
            Request::GetRuns { session_id } if session_id == "same-session" => {
                let agent = format!("on-{}", self.index);
                Response::Runs {
                    session: Some(SessionSummary {
                        id: session_id.clone(),
                        provider_id: Some(agent.clone()),
                        ..Default::default()
                    }),
                    runs: vec![DurableRun {
                        id: "initial".into(),
                        session_id,
                        provider_id: Some(agent),
                        prompt: "identify".into(),
                        state: DurableRunState::Succeeded,
                        ..Default::default()
                    }],
                }
            }
            Request::Submit { turn } => {
                let root = root.expect("the host resolves the project");
                assert_eq!(root, self.root.join(folder));
                assert_eq!(turn.prompt_text(), "identify");
                self.turns.lock().unwrap().push(turn.clone());
                Response::Run {
                    run: DurableRun {
                        id: "same-run".into(),
                        session_id: "same-session".into(),
                        request_id: turn.request_id,
                        sequence: 1,
                        assistant_text: std::fs::read_to_string(root.join("identity.txt")).unwrap(),
                        state: DurableRunState::Succeeded,
                        ..Default::default()
                    },
                }
            }
            _ => return Err(SessionPortError::unsupported("unexpected peer request")),
        })
    }
}

struct Account {
    tunnel_down: std::sync::atomic::AtomicBool,
    catalog: Value,
    computers: Vec<Arc<Fake>>,
    endpoints: Vec<Arc<Computer>>,
}
impl AccessGateway for Account {
    fn catalog(&self) -> Result<Value, ServerError> {
        Ok(self.catalog.clone())
    }
    fn certificate(&self, device: &str, key: &str) -> Result<Value, ServerError> {
        let i = REGISTRATIONS.iter().position(|id| *id == device).unwrap();
        self.computers[i].certificate(device, key)
    }
    fn revoke(&self, _: &str) -> Result<Value, ServerError> {
        unreachable!()
    }
    fn tunnel(
        &self,
        target: &TunnelTarget,
        gateway: Option<&str>,
    ) -> Result<Box<dyn Socket>, ServerError> {
        if self.tunnel_down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ServerError::new("tunnel_unavailable"));
        }
        let TunnelTarget::Folder(folder) = target else {
            unreachable!()
        };
        let folder = folder.as_str();
        let i = if folder == NOTES {
            2
        } else {
            PROJECTS.iter().position(|id| *id == folder).unwrap()
        };
        self.computers[i].tunnel(target, gateway)
    }
}

fn account(root: &std::path::Path) -> Arc<Account> {
    let mut devices = vec![];
    let mut computers = vec![];
    let mut endpoints = vec![];
    for i in 0..3 {
        let computer = Arc::new(Computer {
            index: i,
            root: root.join(DEVICES[i]),
            turns: Default::default(),
            history: Default::default(),
            no_agents: Default::default(),
            unsupported: Default::default(),
            denied: Default::default(),
            project_changes: tokio::sync::watch::channel(0).0,
            flat_reads: Default::default(),
            changes: tokio::sync::watch::channel(0).0,
            catalog_reads: Default::default(),
        });
        let mut folders = vec![json!({
            "id":PROJECTS[i],"name":"product","state":"active",
            "capabilities":["folder.read","folder.write","folder.agent"]
        })];
        if i == 2 {
            folders.push(
                json!({"id":NOTES,"name":"notes","state":"active","capabilities":["folder.read"]}),
            );
            folders.push(json!({"id":"cccc0000-0000-4111-8111-000000000003","name":"withdrawn","state":"paused","capabilities":["folder.read"]}));
        }
        for f in &folders {
            let id = f["id"].as_str().unwrap();
            let path = computer.root.join(id);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("identity.txt"), format!("{}/{id}", DEVICES[i])).unwrap();
        }
        let (name, platform) = if i == 0 {
            ("Studio", "darwin")
        } else {
            ("Office PC", "windows")
        };
        devices.push(json!({"id":REGISTRATIONS[i],"registration_id":REGISTRATIONS[i],"device_id":DEVICES[i],"name":name,"platform":platform,"online":true,"state":"active","folders":folders}));
        endpoints.push(computer.clone());
        computers.push(fake_computer(
            REGISTRATIONS[i],
            computer.clone(),
            Some(computer),
        ));
    }
    Arc::new(Account {
        tunnel_down: Default::default(),
        catalog: json!({"devices":devices}),
        computers,
        endpoints,
    })
}

#[gpui::test]
fn mac_controls_both_windows_projects(cx: &mut TestAppContext) {
    check(0, false, cx)
}
#[gpui::test]
fn windows_controls_mac_and_the_second_windows(cx: &mut TestAppContext) {
    check(1, false, cx)
}
#[gpui::test]
fn second_windows_controls_mac_and_the_first_windows(cx: &mut TestAppContext) {
    check(2, false, cx)
}

#[gpui::test]
fn discovery_precedes_path_grants_and_survives_offline_and_last_path_removal(
    cx: &mut TestAppContext,
) {
    check(0, true, cx);
}

#[gpui::test]
fn windows_shows_mac_projects_from_one_home_grant_and_folds_them_locally(cx: &mut TestAppContext) {
    check(1, true, cx);
}

fn check(here: usize, discovery: bool, cx: &mut TestAppContext) {
    check_access(here, discovery, false, cx)
}

#[gpui::test]
fn an_online_peer_with_a_broken_tunnel_has_one_retry_for_both_channels(cx: &mut TestAppContext) {
    check_access(0, false, true, cx)
}

fn check_access(here: usize, discovery: bool, outage: bool, cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let fleet = account(&root);
    let servers = ServerConnections::new(fleet.clone());
    let (view, cx) = setup(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        crate::features::flags::open_personal_computers_rollout(cx);
    });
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
            p.state.automatic_computer_access = true;
        });
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "login", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    cx.update(|_, cx| {
        crate::features::computers::global(cx).update(cx, |c, cx| {
            c.install(servers.clone(), parse_catalog(&fleet.catalog).unwrap(), cx);
            c.install_fixture(&fleet.catalog, REGISTRATIONS[here], cx);
        })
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
    const TILE: [&str; 3] = [
        "agent-sidebar-grid-machine-aaaa0000-0000-4111-8111-000000000001",
        "agent-sidebar-grid-machine-aaaa0000-0000-4111-8111-000000000002",
        "agent-sidebar-grid-machine-aaaa0000-0000-4111-8111-000000000003",
    ];
    assert!(cx.debug_bounds(TILE[here]).is_none());
    view.read_with(cx, |_, cx| {
        let catalog = crate::features::computers::current(cx).unwrap();
        assert_eq!(catalog.others().count(), 2);
        let labels: std::collections::HashSet<_> =
            catalog.others().map(|d| catalog.device_label(d)).collect();
        assert_eq!(
            labels.len(),
            2,
            "same-name Windows PCs need distinct labels"
        );
    });
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    let verify = |i: usize, folder: &str, cx: &mut VisualTestContext| {
        settle_cloud(&view, cx, "bound project", &|s, cx| {
            assert!(s.files(cx).error.is_none(), "{:?}", s.files(cx).error);
            s.active_context(cx).matches_remote(DEVICES[i], folder)
                && s.explorer
                    .session
                    .read(cx)
                    .workspace()
                    .is_some_and(|w| w.matches_remote(DEVICES[i], folder))
        });
        view.read_with(cx, |s, cx| {
            let explorer = s.explorer.session.read(cx);
            let workspace = explorer.workspace().unwrap();
            let bytes = workspace
                .read_head(std::path::Path::new("identity.txt"), 256)
                .unwrap();
            assert_eq!(
                String::from_utf8(bytes).unwrap(),
                format!("{}/{folder}", DEVICES[i])
            );
        });
    };
    const NOTES_ROW: &str = "agent-sidebar-path-aaaa0000-0000-4111-8111-000000000003-eeee0000-0000-4111-8111-000000000003";
    const PRODUCT_ROW: &str = "agent-sidebar-path-aaaa0000-0000-4111-8111-000000000003-bbbb0000-0000-4111-8111-000000000003";
    if outage {
        use crate::app::sessions::{RemoteAccess, SessionsEvent};
        use std::sync::atomic::Ordering::SeqCst;
        fleet.tunnel_down.store(true, SeqCst);
        click(cx, TILE[1]);
        settle_cloud(&view, cx, "shared remote outage", &|s, cx| {
            s.agent.sessions.read(cx).remote_access(cx) == Some(RemoteAccess::Failed)
        });
        draw(cx);
        assert!(cx.debug_bounds("ade-remote-retry").is_some());
        assert!(cx.debug_bounds("ade-files-switching-error").is_none());
        assert!(cx.debug_bounds("launcher-composer-input").is_none());
        let generation = view.read_with(cx, |s, cx| s.active_context(cx).generation());
        view.update_in(cx, |s, w, cx| {
            s.sessions_event(
                &SessionsEvent::RetryRemote {
                    generation: generation.wrapping_sub(1),
                },
                w,
                cx,
            );
            assert_eq!(
                s.agent.sessions.read(cx).remote_access(cx),
                Some(RemoteAccess::Failed)
            );
        });
        fleet.tunnel_down.store(false, SeqCst);
        click(cx, "ade-remote-retry");
        verify(1, PROJECTS[1], cx);
        settle_cloud(&view, cx, "directory recovered", &|s, cx| {
            let sessions = s.agent.sessions.read(cx);
            sessions.remote_access(cx) == Some(RemoteAccess::Ready)
                && sessions
                    .directory_issue(&sessions.active_machine())
                    .is_none()
        });
        draw(cx);
        assert!(cx.debug_bounds("ade-remote-retry").is_none());
        assert!(cx.debug_bounds("launcher-composer-input").is_some());
        assert!(fleet.endpoints[1].turns.lock().unwrap().is_empty());
        return;
    }
    if discovery {
        let update = |cx: &mut VisualTestContext, data: &Value| {
            cx.update(|_, cx| {
                crate::features::computers::global(cx).update(cx, |c, cx| {
                    c.install_fixture(data, REGISTRATIONS[here], cx);
                    cx.notify();
                });
            });
            cx.run_until_parked();
            draw(cx);
        };
        if here == 1 {
            let mut ready = fleet.catalog.clone();
            ready["devices"][0]["folders"][0]["is_home"] = json!(true);
            fleet.endpoints[0]
                .history
                .lock()
                .unwrap()
                .extend((0..9).map(|i| {
                    SessionSummary {
                        id: format!("mac-chat-{i}"),
                        provider_id: Some("claude".into()),
                        title: Some(format!("Review {i}")),
                        project_id: Some(
                            match i {
                                0..=4 => "code",
                                5..=7 => "desk",
                                _ => "home",
                            }
                            .into(),
                        ),
                        ..Default::default()
                    }
                }));
            use std::sync::atomic::Ordering::SeqCst;
            let peer = &fleet.endpoints[0];
            peer.unsupported.store(true, SeqCst);
            update(cx, &ready);
            click(cx, TILE[0]);
            verify(0, PROJECTS[0], cx);
            settle_cloud(&view, cx, "explicit project directory error", &|s, cx| {
                let sessions = s.agent.sessions.read(cx);
                sessions.directory_issue(&sessions.active_machine()).is_some()
            });
            draw(cx);
            assert!(cx.debug_bounds("agent-sidebar-directory-issue").is_some());
            assert_eq!(peer.flat_reads.load(SeqCst), 0, "no silent fallback");
            peer.unsupported.store(false, SeqCst);
            cx.executor().advance_clock(std::time::Duration::from_secs(31));
            settle_cloud(&view, cx, "Mac project directory", &|s, cx| {
                s.agent.sessions.read(cx).library().cards.iter().any(|c| {
                    c.sessions
                        .iter()
                        .any(|p| p.thread_id() == Some("mac-chat-8"))
                })
            });
            draw(cx);
            let rows = |cx: &mut VisualTestContext| {
                view.read_with(cx, |s, cx| s.agent.sidebar.read(cx).grouped_rows_for_test())
            };
            let all = rows(cx);
            assert!(cx.debug_bounds("agent-sidebar-directory-issue").is_none());
            assert_eq!(peer.flat_reads.load(SeqCst), 0);
            assert_eq!(all.len(), 9);
            assert!(cx.debug_bounds("agent-sidebar-group-search").is_none());
            const CODE: &str =
                "agent-sidebar-path-remote-aaaa0000-0000-4111-8111-000000000001-code";
            click(cx, CODE);
            assert_eq!(rows(cx), all[5..]);
            click(cx, CODE);
            assert_eq!(rows(cx), all);
            view.read_with(cx, |s, cx| {
                let library = s.agent.sessions.read(cx).library();
                for (i, id) in all.iter().enumerate() {
                    let card = library.card(id).unwrap();
                    assert_eq!(card.space.is_some(), (5..=7).contains(&i));
                    let pane = &card.sessions[0];
                    assert_eq!(pane.thread_id().unwrap(), format!("mac-chat-{i}"));
                    assert_eq!(pane.remote_folder.as_deref(), Some(PROJECTS[0]));
                    assert!(pane.folder.is_none());
                }
            });
            // A notification after recovery must still reach the selected reader.
            peer.denied.store(true, SeqCst);
            peer.project_changes.send_replace(1);
            settle_cloud(&view, cx, "scope denied", &|s, cx| {
                let sessions = s.agent.sessions.read(cx);
                sessions.directory_issue(&sessions.active_machine()).is_some()
                    && all.iter().all(|id| !sessions.listed(sessions.library().card(id).unwrap()))
            });
            assert!(cx.debug_bounds(CODE).is_none());
            peer.denied.store(false, SeqCst);
            cx.executor().advance_clock(std::time::Duration::from_secs(31));
            settle_cloud(&view, cx, "reauthorized directory", &|s, cx| {
                let sessions = s.agent.sessions.read(cx);
                sessions.directory_issue(&sessions.active_machine()).is_none()
                    && s.agent.sidebar.read(cx).grouped_rows_for_test() == all
            });
            assert_eq!(peer.flat_reads.load(SeqCst), 0);
            assert!(fleet.endpoints[0].turns.lock().unwrap().is_empty());
            return;
        }
        // The setup guide is reached from cloud creation in an enabled workspace.
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(|p| p.experimental.cloud_workspace = true, cx);
            });
        });
        cx.run_until_parked();
        draw(cx);
        // Visibility belongs to this sidebar, independent of grants and platform.
        let mut linux = fleet.catalog.clone();
        linux["devices"][2]["platform"] = json!("linux");
        update(cx, &linux);
        for remote in [1, 2] {
            for hidden in [true, false] {
                cx.update(|_, cx| {
                    crate::features::computers::global(cx).update(cx, |c, cx| {
                        c.set_sidebar_hidden(DEVICES[here], true, cx);
                        assert!(!c.sidebar_hidden(DEVICES[here]));
                        c.set_sidebar_hidden(DEVICES[remote], hidden, cx);
                        assert_eq!(c.sidebar_hidden(DEVICES[remote]), hidden);
                        assert_eq!(c.others().count(), 2);
                        assert!(
                            c.other_device(DEVICES[remote])
                                .unwrap()
                                .shared_paths()
                                .any(|f| f.agent())
                        );
                    });
                });
                cx.run_until_parked();
                draw(cx);
                assert_eq!(cx.debug_bounds(TILE[remote]).is_none(), hidden);
                update(cx, &linux);
                assert_eq!(cx.debug_bounds(TILE[remote]).is_none(), hidden);
                if hidden {
                    click(cx, "agent-sidebar-grid-add");
                    click(cx, "ade-new-machine-guide");
                    click(cx, "agent-sidebar-restore-computer");
                    click(cx, "ade-new-machine-guide-back");
                    command(&view, cx, Command::Escape);
                    draw(cx);
                    assert!(cx.debug_bounds(TILE[remote]).is_some());
                }
            }
        }
        let mut no_paths = fleet.catalog.clone();
        no_paths["devices"][1]["folders"] = json!([]);
        no_paths["devices"][1]["name"] = json!("Studio");
        no_paths["devices"][1]["platform"] = json!("darwin");
        no_paths["devices"][2]["managed_by"] = json!("cloud");
        let mut duplicate = no_paths["devices"][1].clone();
        duplicate["id"] = json!(REGISTRATIONS[1].to_uppercase());
        no_paths["devices"].as_array_mut().unwrap().push(duplicate);
        update(cx, &no_paths);
        assert!(cx.debug_bounds(TILE[2]).is_none(), "cloud alias");
        view.read_with(cx, |_, cx| {
            assert_eq!(
                crate::features::computers::current(cx)
                    .unwrap()
                    .others()
                    .count(),
                1
            );
        });
        let empty = |cx: &mut VisualTestContext, message: &str| {
            view.read_with(cx, |s, cx| {
                assert_eq!(s.active_context(cx).machine().remote_id(), Some(DEVICES[1]));
                assert!(s.active_context(cx).workspace().is_none());
                assert!(s.active_context(cx).card().is_none());
                assert!(s.agent.sessions.read(cx).shown().is_none());
                assert!(!s.agent.sessions.read(cx).chat_visible(cx));
                assert!(s.explorer.session.read(cx).workspace().is_none());
                assert_eq!(
                    crate::features::computers::machine_notice(DEVICES[1], cx),
                    message
                );
            });
        };
        click(cx, TILE[1]);
        empty(cx, "hosts.paths.shareHere");
        let mut asleep = no_paths.clone();
        asleep["devices"][1]["online"] = json!(false);
        update(cx, &asleep);
        empty(cx, "hosts.catalog.offline");
        click(cx, "agent-sidebar-grid-machine-local");
        click(cx, TILE[1]);
        empty(cx, "hosts.catalog.offline");
        update(cx, &fleet.catalog);
        empty(cx, "hosts.paths.choose");
        assert!(fleet.computers[1].tunnels.lock().unwrap().is_empty());
        let endpoint = &fleet.endpoints[1];
        endpoint
            .no_agents
            .store(true, std::sync::atomic::Ordering::SeqCst);
        click(cx, TILE[1]);
        verify(1, PROJECTS[1], cx);
        click(cx, "launcher-composer-input");
        cx.simulate_input("keep this draft");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("launcher-remote-unavailable").is_some());
        assert!(cx.debug_bounds("launcher-model-default").is_none());
        assert!(endpoint.turns.lock().unwrap().is_empty());
        endpoint
            .no_agents
            .store(false, std::sync::atomic::Ordering::SeqCst);
        click(cx, "launcher-setup-action");
        assert!(cx.debug_bounds("launcher-agent-on-1").is_some());
        click(cx, "launcher-agent-on-1");
        let before = endpoint
            .catalog_reads
            .load(std::sync::atomic::Ordering::SeqCst);
        endpoint
            .no_agents
            .store(true, std::sync::atomic::Ordering::SeqCst);
        endpoint.changes.send_replace(1);
        settle_cloud(&view, cx, "Host catalog notification", &|_, _| {
            endpoint
                .catalog_reads
                .load(std::sync::atomic::Ordering::SeqCst)
                > before
        });
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("launcher-remote-unavailable").is_some());
        assert!(cx.debug_bounds("launcher-agent-on-1").is_none());
        assert!(endpoint.turns.lock().unwrap().is_empty());
        endpoint
            .no_agents
            .store(false, std::sync::atomic::Ordering::SeqCst);
        click(cx, "launcher-setup-action");
        assert!(cx.debug_bounds("launcher-agent-on-1").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        assert!(
            endpoint.turns.lock().unwrap().is_empty(),
            "retry must not send the draft"
        );
        update(cx, &no_paths);
        empty(cx, "hosts.paths.shareHere");
        let mut removed = no_paths;
        removed["devices"]
            .as_array_mut()
            .unwrap()
            .retain(|d| d["device_id"] == DEVICES[0]);
        update(cx, &removed);
        assert!(cx.debug_bounds(TILE[1]).is_none());
        view.read_with(cx, |s, cx| assert!(s.active_context(cx).machine().is_local()));

        // The second Windows machine appears before its signed home.
        // Enter only after that exact machine supplies the grant.
        let mut pending = fleet.catalog.clone();
        pending["devices"][2]["folders"] = json!([]);
        update(cx, &pending);
        click(cx, TILE[2]);
        // This thread exists only in the Windows Server's durable history.
        // The Mac has neither a saved card nor a live status for it.
        fleet.endpoints[2].history.lock().unwrap().push(SessionSummary {
            id: "saved-on-windows".into(),
            title: Some("Earlier conversation".into()),
            provider_id: Some("on-2".into()),
            ..Default::default()
        });
        let mut ready = fleet.catalog.clone();
        ready["devices"][2]["folders"][0]["is_home"] = json!(true);
        update(cx, &ready);
        verify(2, PROJECTS[2], cx);
        draw(cx);
        assert!(cx.debug_bounds(PRODUCT_ROW).is_none(), "home needs no heading");
        assert!(cx.debug_bounds(NOTES_ROW).is_some(), "keep the other group");
        view.read_with(cx, |s, cx| {
            assert_eq!(s.agent.sessions.read(cx).remote_chat_folder(DEVICES[2], cx).as_deref(), Some(PROJECTS[2]));
        });
        settle_cloud(&view, cx, "restore Windows history without a live status", &|s, cx| {
            s.agent.sessions.read(cx).library().cards.iter().any(|card| {
                card.sessions.iter().any(|item| item.thread_id() == Some("saved-on-windows"))
            })
        });
        let check_history = |cx: &mut VisualTestContext, stage: &str| {
            draw(cx);
            assert!(
                cx.debug_bounds("agent-sidebar-row-0").is_some(),
                "the chat row disappeared during {stage}"
            );
            view.read_with(cx, |s, cx| {
                let sessions = s.agent.sessions.read(cx);
                let cards: Vec<_> = sessions.library().cards.iter().filter(|card| {
                    sessions.listed(card) && card.sessions.iter().any(|item| {
                        item.thread_id() == Some("saved-on-windows")
                            && item.remote_device.as_deref() == Some(DEVICES[2])
                            && item.remote_folder.as_deref() == Some(PROJECTS[2])
                    })
                }).collect();
                assert_eq!(cards.len(), 1);
                assert_eq!(cards[0].title(), Some("Earlier conversation"));
                cards[0].id.clone()
            })
        };
        let saved = check_history(cx, "initial load");
        view.update_in(cx, |s, _, cx| s.sidebar.update(cx, |sb, cx| sb.open_files(cx)));
        cx.run_until_parked();
        draw(cx);
        for tab in ["inspector-tab-screen", "inspector-tab-files"] {
            click(cx, tab);
            cx.update(|_, cx| {
                crate::features::computers::server_status_feed(cx).update(cx, |feed, cx| {
                    feed.mark_seen(DEVICES[2], "saved-on-windows", cx);
                });
            });
            cx.run_until_parked();
            draw(cx);
            assert_eq!(check_history(cx, tab), saved);
        }
        let mut reconnecting = ready.clone();
        reconnecting["devices"][2]["online"] = json!(false);
        update(cx, &reconnecting);
        assert_eq!(check_history(cx, "disconnect"), saved);
        view.read_with(cx, |s, cx| {
            assert!(!s.agent.sessions.read(cx).chat_visible(cx), "no offline channel");
        });
        update(cx, &ready);
        assert_eq!(check_history(cx, "reconnect"), saved);
        // Neither machine has a hosted project. The open screen must still
        // give way to local files, and be offered again on the other computer.
        click(cx, "inspector-tab-screen");
        view.read_with(cx, |s, cx| assert!(s.sidebar.read(cx).viewing_screen(cx)));
        click(cx, "agent-sidebar-grid-machine-local");
        assert!(cx.debug_bounds("agent-sidebar-row-0").is_none());
        assert!(cx.debug_bounds("inspector-tab-screen").is_none());
        assert!(cx.debug_bounds("inspector-tab-files").is_some());
        view.read_with(cx, |s, cx| {
            assert!(s.right_shows(Surface::Files, cx));
            assert!(!s.cloud.read(cx).screen_shown(cx));
        });
        click(cx, TILE[2]);
        verify(2, PROJECTS[2], cx);
        assert!(cx.debug_bounds("inspector-tab-screen").is_some());
        view.read_with(cx, |s, cx| assert!(s.sidebar.read(cx).viewing_screen(cx)));
        assert_eq!(check_history(cx, "machine switch"), saved);
        view.update(cx, |s, cx| s.sidebar.update(cx, |sb, cx| sb.collapse(cx)));
        update(cx, &reconnecting);
        update(cx, &ready);
        view.read_with(cx, |s, cx| assert!(!s.panes.read(cx).right().open));
        return;
    }
    if here == 0 {
        click(cx, "launcher-folder");
        assert!(cx.debug_bounds("place-path-aaaa0000-0000-4111-8111-000000000001-bbbb0000-0000-4111-8111-000000000001").is_none());
        assert!(cx.debug_bounds("place-path-aaaa0000-0000-4111-8111-000000000003-cccc0000-0000-4111-8111-000000000003").is_none());
        click(
            cx,
            "place-path-aaaa0000-0000-4111-8111-000000000003-eeee0000-0000-4111-8111-000000000003",
        );
        view.read_with(cx, |s, cx| {
            assert!(s.active_context(cx).machine().is_local())
        });
        click(
            cx,
            "place-path-aaaa0000-0000-4111-8111-000000000002-bbbb0000-0000-4111-8111-000000000002",
        );
        verify(1, PROJECTS[1], cx);
        view.read_with(cx, |s, cx| {
            assert!(s.agent.sessions.read(cx).chat_visible(cx))
        });
        click(cx, "agent-sidebar-grid-machine-local");
    }
    for i in (0..3).filter(|i| *i != here) {
        let device = DEVICES[i];
        let folder = PROJECTS[i];
        let old = view.read_with(cx, |s, cx| s.active_context(cx).clone());
        click(cx, TILE[i]);
        if i == 2 {
            view.read_with(cx, |s, cx| assert_eq!(s.active_context(cx), &old));
            assert!(fleet.computers[i].tunnels.lock().unwrap().is_empty());
            assert!(
                cx.debug_bounds("agent-sidebar-project-aaaa0000-0000-4111-8111-000000000003-cccc0000-0000-4111-8111-000000000003")
                .is_none()
            );
            click(
                cx,
                "agent-sidebar-project-aaaa0000-0000-4111-8111-000000000003-eeee0000-0000-4111-8111-000000000003",
            );
            verify(i, NOTES, cx);
            view.read_with(cx, |s, cx| {
                assert!(!s.agent.sessions.read(cx).chat_visible(cx))
            });
            assert!(cx.debug_bounds(NOTES_ROW).is_some());
            assert!(cx.debug_bounds(PRODUCT_ROW).is_some());
            assert!(cx.debug_bounds("agent-sidebar-path-aaaa0000-0000-4111-8111-000000000003-cccc0000-0000-4111-8111-000000000003").is_none());
            click(cx, PRODUCT_ROW);
        }
        verify(i, folder, cx);
        let chosen = view.read_with(cx, |s, cx| {
            let sessions = s.agent.sessions.read(cx);
            assert!(sessions.chat_visible(cx));
            let card = sessions.library().card(sessions.shown().unwrap()).unwrap();
            let session = &card.sessions[0];
            assert_eq!(session.remote_device.as_deref(), Some(device));
            session.remote_folder.clone().unwrap()
        });
        assert_eq!(chosen, folder);
        view.read_with(cx, |s, cx| {
            let badge = s.sidebar.read(cx).active_computer_badge(None, false, cx);
            assert!(
                badge.location.0.ends_with(" › product"),
                "{:?}",
                badge.location
            );
        });
        assert!(servers.display_path(DEVICES[here], folder).is_none());
        let shared = servers
            .display_path(device, folder)
            .expect("authorized root hint");
        assert!(shared.ends_with(folder), "{shared}");
        if i == 2 {
            let tile = cx.debug_bounds(TILE[i]).unwrap().center();
            cx.simulate_mouse_down(tile, MouseButton::Right, Modifiers::none());
            cx.simulate_mouse_up(tile, MouseButton::Right, Modifiers::none());
            draw(cx);
            const NOTES_CHOICE: &str = "agent-sidebar-project-aaaa0000-0000-4111-8111-000000000003-eeee0000-0000-4111-8111-000000000003";
            assert!(cx.debug_bounds(NOTES_CHOICE).is_none());
            assert!(
                cx.debug_bounds("agent-sidebar-toggle-remote-mute")
                    .is_some()
            );
            assert!(cx.debug_bounds("agent-sidebar-hide-computer").is_some());
            click(cx, "agent-sidebar-inspect-settings");
            assert!(cx.debug_bounds("inspector-settings-appearance").is_none());
            click(cx, "inspector-settings-back");
            if !view.read_with(cx, |s, cx| s.sidebar.read(cx).open(cx)) {
                command(&view, cx, Command::ToggleRightSidebar);
                draw(cx);
            }
            click(cx, "inspector-tab-files");
            click(cx, NOTES_CHOICE);
            verify(i, NOTES, cx);
            view.read_with(cx, |s, cx| {
                assert!(!s.agent.sessions.read(cx).chat_visible(cx))
            });
            click(cx, PRODUCT_ROW);
            verify(i, folder, cx);
        }
        // Go through the actual launcher, menu and first send. A direct
        // Channel 1 submit would miss a bypassed picker or a defaulted turn.
        const CHOICES: [&str; 3] = [
            "launcher-agent-on-0",
            "launcher-agent-on-1",
            "launcher-agent-on-2",
        ];
        assert!(cx.debug_bounds("launcher-folder").is_some());
        click(cx, "launcher-agent-picker");
        assert!(cx.debug_bounds("launcher-agent-first").is_some());
        for (other, selector) in CHOICES.iter().enumerate() {
            assert_eq!(cx.debug_bounds(selector).is_some(), i == other);
        }
        click(cx, CHOICES[i]);
        click(cx, "launcher-model-1");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        click(cx, "launcher-composer-input");
        cx.simulate_input("identify");
        cx.run_until_parked();
        draw(cx);
        click(cx, "launcher-send");
        assert!(cx.debug_bounds("launcher-agent-picker").is_none());
        settle_cloud(
            &view,
            cx,
            "first turn reaches the selected host",
            &|_, _| !fleet.endpoints[i].turns.lock().unwrap().is_empty(),
        );
        {
            let turns = fleet.endpoints[i].turns.lock().unwrap();
            assert_eq!(turns.len(), 1);
            assert_eq!(turns[0].provider_id, Some(format!("on-{i}")));
            assert_eq!(turns[0].model_id, Some(format!("large-{i}")));
            // An advertised mode is not an explicit choice. The first turn
            // must leave the host's permission policy untouched.
            assert_eq!(turns[0].mode_id, None);
        }
        assert!(fleet.endpoints[here].turns.lock().unwrap().is_empty());
        // Screen and Files share one chat. A focus notification with no
        // status inventory must not evict the card or change the active path.
        if here == 0 && i == 1 {
            settle_cloud(&view, cx, "remote chat retained", &|s, cx| {
                let sessions = s.agent.sessions.read(cx);
                sessions
                    .shown()
                    .and_then(|id| sessions.library().card(id))
                    .is_some_and(|card| {
                        sessions.listed(card)
                            && card.sessions[0].thread_id() == Some("same-session")
                    })
            });
            let card_id = view.read_with(cx, |s, cx| {
                s.agent.sessions.read(cx).shown().unwrap().to_owned()
            });
            view.update_in(cx, |s, _, cx| {
                s.sidebar.update(cx, |sb, cx| sb.open_files(cx));
            });
            cx.run_until_parked();
            draw(cx);
            for (tab, screen) in [
                ("inspector-tab-screen", true),
                ("inspector-tab-files", false),
            ] {
                click(cx, tab);
                cx.update(|_, cx| {
                    crate::features::computers::server_status_feed(cx).update(cx, |feed, cx| {
                        feed.mark_seen(device, "same-session", cx);
                    });
                });
                cx.run_until_parked();
                draw(cx);
                view.read_with(cx, |s, cx| {
                    assert_eq!(s.sidebar.read(cx).viewing_screen(cx), screen);
                    assert!(s.active_context(cx).matches_remote(device, folder));
                    let sessions = s.agent.sessions.read(cx);
                    assert!(sessions.chat_visible(cx));
                    assert_eq!(sessions.shown(), Some(card_id.as_str()));
                    assert!(sessions.listed(sessions.library().card(&card_id).unwrap()));
                });
            }
        }
        // The sidebar action must reopen the launcher for this path and
        // remember its selection without sending a second message.
        command(&view, cx, Command::NewThread);
        cx.run_until_parked();
        draw(cx);
        click(cx, "launcher-agent-picker");
        assert!(
            cx.debug_bounds("launcher-model-1").is_some(),
            "the first agent has no models"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        assert_eq!(fleet.endpoints[i].turns.lock().unwrap().len(), 1);
        if here == 0 && i == 1 {
            use crate::agent::contract::session_port::SessionBindingMode;
            use crate::features::agent_bench::ItemKind;
            use crate::features::chat_session::UnifiedChatConversation;
            // Exercise the actual retained-tab entry point, not a pre-bound
            // test port. The first advertised Agent is deliberately wrong.
            let (sessions, bench) =
                view.read_with(cx, |s, _| (s.agent.sessions.clone(), s.agent.bench.clone()));
            let card = sessions.read_with(cx, |s, _| {
                s.library()
                    .cards
                    .iter()
                    .find(|card| {
                        card.sessions.iter().any(|session| {
                            session.thread_id() == Some("same-session")
                                && session.remote_device.as_deref() == Some(device)
                        })
                    })
                    .unwrap()
                    .id
                    .clone()
            });
            let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
            bench.update(cx, |w, cx| w.close_tab(tab, cx));
            cx.run_until_parked();
            assert!(!sessions.read_with(cx, |s, _| s.is_open_for_test(&card)));
            sessions.update_in(cx, |s, window, cx| s.show_for_test(&card, window, cx));
            cx.run_until_parked();
            draw(cx);
            let chat = bench.read_with(cx, |w, _| {
                w.active_item_view(ItemKind::Chat)
                    .unwrap()
                    .downcast::<UnifiedChatConversation>()
                    .ok()
                    .unwrap()
            });
            let ctrl = chat.read_with(cx, |chat, _| chat.controller().clone());
            settle_cloud(&view, cx, "reopened tab is bound", &|_, _| {
                matches!(
                    ctrl.snapshot().binding_mode,
                    SessionBindingMode::BoundSaved { .. }
                )
            });
            assert_eq!(
                ctrl.snapshot().selected_provider_id,
                Some(format!("on-{i}"))
            );
            ctrl.set_draft("identify".into());
            ctrl.submit_draft().unwrap();
            settle_cloud(
                &view,
                cx,
                "follow-up reaches the original Agent",
                &|_, _| fleet.endpoints[i].turns.lock().unwrap().len() == 2,
            );
            let turns = fleet.endpoints[i].turns.lock().unwrap();
            assert_eq!(turns[1].session_id.as_deref(), Some("same-session"));
            assert_eq!(turns[1].provider_id, turns[0].provider_id);
        }
        click(cx, "agent-sidebar-grid-machine-local");
        click(cx, TILE[i]);
        verify(i, folder, cx);
        if i == 2 {
            view.update_in(cx, |s, w, cx| {
                let delayed = crate::app::agent_sidebar::AgentSidebarEvent::OpenRemoteProject {
                    device: device.into(),
                    folder: NOTES.into(),
                    authority: crate::app::cloud_authority::account_key(cx).unwrap(),
                    generation: old.generation(),
                };
                s.agent_sidebar_event(&delayed, w, cx);
                assert!(s.active_context(cx).matches_remote(device, folder));
            });
            // The remembered project is gone. Its one remaining sibling must
            // not silently replace it, even on a fresh click from Local.
            click(cx, "agent-sidebar-grid-machine-local");
            let mut reduced = fleet.catalog.clone();
            reduced["devices"][i]["folders"]
                .as_array_mut()
                .unwrap()
                .remove(0);
            cx.update(|_, cx| {
                crate::features::computers::global(cx).update(cx, |c, cx| {
                    c.install_fixture(&reduced, REGISTRATIONS[here], cx);
                    cx.notify();
                });
            });
            cx.run_until_parked();
            draw(cx);
            click(cx, TILE[i]);
            view.read_with(cx, |s, cx| {
                assert!(s.active_context(cx).machine().is_local())
            });
            click(
                cx,
                "agent-sidebar-project-aaaa0000-0000-4111-8111-000000000003-eeee0000-0000-4111-8111-000000000003",
            );
            verify(i, NOTES, cx);
            view.read_with(cx, |s, cx| {
                assert!(!s.agent.sessions.read(cx).chat_visible(cx))
            });
        }
    }
    assert!(fleet.computers[here].tunnels.lock().unwrap().is_empty());
}

#[test]
fn retained_snapshots_never_wait_for_an_unresponsive_remote_server() {
    use crate::agent::contract::session_port::{AgentSessionPort, ProviderCapability};
    use crate::features::chat_session::UnifiedSessionController;
    use crate::features::session_ports::LazyRemoteAgentSessionPort;
    use crate::wake::Wake;
    use po_server_runtime::testing::{FOLDER, fake_with_handler};
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    struct SlowServer {
        requests: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl Channel1Handler for SlowServer {
        fn handle_with_root(
            &self,
            _: &str,
            _: Option<std::path::PathBuf>,
            req: Request,
        ) -> Result<Response, SessionPortError> {
            if !matches!(req, Request::Capabilities { .. }) {
                return Err(SessionPortError::unsupported("unexpected request"));
            }
            self.requests.send(()).unwrap();
            self.release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let provider = ProviderCapability::from_catalog("codex", "Codex", None, vec![], vec![]);
            let caps = MachineCapabilities::remote_computer(vec![provider]);
            Ok(Response::Capabilities { capabilities: caps })
        }
    }

    let (requests, seen) = mpsc::channel();
    let (allow, release) = mpsc::channel();
    let dir = tempfile::tempdir().unwrap();
    let handler = SlowServer {
        requests,
        release: Mutex::new(release),
    };
    let peer = fake_with_handler(dir.path().into(), Some(Arc::new(handler)));
    let port = Arc::new(LazyRemoteAgentSessionPort::new(
        ServerConnections::new(peer),
        FOLDER.into(),
        "Slow PC".into(),
    ));
    let (notified, ready) = mpsc::channel();
    let unsubscribe = port
        .subscribe_wake(Arc::new(move || {
            let _ = notified.send(());
        }))
        .unwrap();
    let (wake, _changes) = Wake::channel();
    let controller = UnifiedSessionController::new(port.clone(), None, None, wake);
    seen.recv_timeout(Duration::from_secs(3))
        .expect("discovery started");
    // The remote response is still withheld while the sidebar reads every tab.
    for _ in 0..50 {
        assert!(controller.snapshot().capabilities.providers.is_empty());
    }
    allow.send(()).unwrap();
    ready
        .recv_timeout(Duration::from_secs(3))
        .expect("discovery woke UI");
    assert_eq!(
        controller.snapshot().selected_provider_id.as_deref(),
        Some("codex")
    );
    assert_eq!(port.capabilities().providers[0].id, "codex");
    assert!(seen.try_recv().is_err(), "only one discovery per cold port");
    unsubscribe();
}

#[test]
fn browsing_a_peer_does_not_read_its_first_file_and_manual_refusals_stay_in_the_pane() {
    use po_client::server_access::{
        connections::ServerConnections, files::Opened, protocol::MAX_FILE_BYTES,
    };
    use po_file_bench::{documents::Intent, file_bench::workbench::runtime::Runtime};
    use po_server_runtime::testing::{ACCOUNT, DEVICE, FOLDER, fake};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    // Match the Server's stored grant, including Windows verbatim-prefix handling.
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let name = "NTUSER.DAT";
    std::fs::File::create(root.join(name))
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    std::fs::write(root.join("notes.txt"), "notes").unwrap();
    let mut files = Runtime::default();
    files.starting_file = true;
    let wake = Default::default();
    files.open_device(
        ServerConnections::new(fake(root)),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: FOLDER.into(),
            name: "Home".into(),
            computer_name: "Office PC".into(),
            writable: true,
        },
        &wake,
    );
    let settle = |files: &mut Runtime| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            files.poll(&wake);
            assert!(files.error.is_none(), "window dialog: {:?}", files.error);
            if !files.busy() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    settle(&mut files);
    // The startup decision runs on the poll following workspace attachment.
    settle(&mut files);
    assert!(files.workspace.is_some());
    assert_eq!(files.retained_slots(), [0]);

    files.begin(Intent::OpenFile(name.into()), &wake);
    settle(&mut files);
    let failure = files.read_failure(files.active_slot()).unwrap();
    assert_eq!(failure.path, std::path::Path::new(name));
    assert!(failure.error.contains(&(MAX_FILE_BYTES / (1024 * 1024)).to_string()));
    assert!(!failure.error.contains("unsupported_file"));
    files.begin(Intent::OpenFile("notes.txt".into()), &wake);
    settle(&mut files);
    assert_eq!(files.opened().unwrap().1, std::path::Path::new("notes.txt"));
}
