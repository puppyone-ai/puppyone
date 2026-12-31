//! The right side while the left sidebar lists the computers: the left side
//! chooses the chat, the right side the computer, and neither moves the other.
use super::sidebar_computers::{click, enable, seven_computers};
use super::*;
use crate::app::{active_context::WorkspaceTarget, right_sidebar::Look, sessions::Machine};
use crate::features::settings::{ComputersPanel, DeviceWall, Page};

fn computers(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = seven_computers(cx);
    change(&view, cx, |p| {
        p.experimental.cloud_workspace = true;
        p.experimental.cloud_computer_screen = true;
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

fn change(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut crate::features::settings::Preferences) + 'static,
) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| p.change(change, cx));
    });
    cx.run_until_parked();
    draw(cx);
}

fn look(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<Look> {
    view.read_with(cx, |s, cx| {
        let side = s.sidebar.read(cx);
        side.open(cx).then(|| side.look(cx)).flatten()
    })
}

/// The folder the right side is on.
fn opened(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<WorkspaceTarget> {
    view.read_with(cx, |s, cx| s.sidebar.read(cx).place(cx)?.1)
}

fn chat_machine(view: &Entity<Shell>, cx: &VisualTestContext) -> Machine {
    view.read_with(cx, |s, cx| s.agent.sessions.read(cx).active_machine())
}

fn streamed(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<Machine> {
    view.read_with(cx, |s, _| s.agent.overview.focused_machine().cloned())
}

fn has(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn tile(cx: &mut VisualTestContext, key: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(
        format!("computers-panel-tile-{key}").into_boxed_str(),
    ))
}

fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    (temp, root)
}

/// This Mac can show an iPhone, which is also what lets devices be added.
fn phones_supported(cx: &mut VisualTestContext) {
    use crate::platform::iphone::{State, TestPhone};
    cx.update(|_, cx| cx.set_global(TestPhone(State::Permission, None)));
}

fn cloud(i: usize) -> Machine {
    Machine::cloud(format!("project-{i}"))
}

#[gpui::test]
fn one_button_opens_every_computer_beside_the_chat(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let left = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    assert!(
        !has(cx, "agent-sidebar-overview"),
        "one entrance, top right"
    );
    assert!(!has(cx, "toggle-right-sidebar-mark"), "not one computer's");
    click(cx, "toggle-right-sidebar");
    assert!(!has(cx, "device-home"), "nothing covers the window");
    assert_eq!(cx.debug_bounds("agent-sidebar-device-local"), Some(left));
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert!(has(cx, "inspector-tab-files"));
    assert!(
        !has(cx, "inspector-tab-screen"),
        "this display is right here"
    );
    assert!(!has(cx, "inspector-resource-row"), "one row, not two");
    assert!(tile(cx, "local").is_none(), "each device appears once");

    click(cx, "computers-panel-tile-project-2");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
    assert_eq!(streamed(&view, cx), Some(cloud(2)));
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    assert!(tile(cx, "project-2").is_none());
    let panel = cx.debug_bounds("computers-panel").unwrap();
    let large = cx.debug_bounds("computers-panel-screen").unwrap();
    let mut small: Vec<_> = ["local".to_owned()]
        .into_iter()
        .chain([1, 3, 4, 5, 6].map(|i| format!("project-{i}")))
        .map(|key| tile(cx, &key).unwrap_or_else(|| panic!("missing {key}")))
        .collect();
    for (i, b) in small.iter().enumerate() {
        assert!(b.top() > large.bottom());
        assert!(b.left() >= panel.left() && b.right() <= panel.right());
        assert!(b.bottom() <= panel.bottom(), "seven computers fit the page");
        assert!(small[..i].iter().all(|other| !other.intersects(b)));
    }
    // The order never changes: only the large one leaves its place.
    small.dedup_by(|b, a| (a.top(), a.left()) < (b.top(), b.left()));
    assert_eq!(small.len(), 1, "small ones keep the sidebar's order");

    click(cx, "computers-panel-tile-local");
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(streamed(&view, cx), None, "no stream behind the files");
    click(cx, "inspector-computer-identity");
    assert_eq!(look(&view, cx), None);
    assert!(has(cx, "toggle-right-sidebar"));
}

#[gpui::test]
fn choosing_a_chat_leaves_the_computer_on_the_right(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = computers(cx);
    let cloud_card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.insert_saved_cloud_for_test("project-1", "run-1", "Report");
            cx.notify();
            card
        })
    });
    // Something is running on this Mac, so its pane has a title.
    let tab = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)[0].clone()
    });
    let group = tab.group.unwrap();
    view.update_in(cx, |s, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, true, w, cx));
        let item = std::rc::Rc::new(TerminalItem::of(terminal, "repo".into(), None));
        s.agent
            .bench
            .update(cx, |b, cx| b.place(group, Some(tab.tab), item, cx));
    });
    cx.run_until_parked();
    draw(cx);
    let local = view.read_with(cx, |s, cx| {
        s.agent.sessions.read(cx).shown().unwrap().to_owned()
    });
    let open = |view: &Entity<Shell>, cx: &mut VisualTestContext, card: &str| {
        let card = card.to_owned();
        view.update_in(cx, |s, w, cx| {
            s.agent
                .sidebar
                .update(cx, |side, cx| side.show_card(&card, None, w, cx));
        });
        cx.run_until_parked();
        draw(cx);
    };
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-3");
    // The name beside the title is the one way to follow the chat.
    click(
        cx,
        Box::leak(format!("workbench-pane-location-{group}").into_boxed_str()),
    );
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));

    click(cx, "computers-panel-tile-project-3");
    open(&view, cx, &cloud_card);
    assert_eq!(chat_machine(&view, cx), cloud(1));
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(3))));
    assert_eq!(streamed(&view, cx), Some(cloud(3)));

    click(cx, "computers-panel-tile-project-1");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(1))));
    assert_eq!(chat_machine(&view, cx), cloud(1));

    // Files stay just as well as a screen does.
    click(cx, "inspector-tab-files");
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(1))));
    open(&view, cx, &local);
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(1))));
    assert_eq!(
        opened(&view, cx),
        Some(WorkspaceTarget::Cloud("project-1".into()))
    );

    // Closed and opened again, it shows what it showed.
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    open(&view, cx, &cloud_card);
    click(cx, "agent-sidebar-device-local");
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(1))));
}

#[gpui::test]
fn the_large_screen_widens_for_use_and_escape_gives_the_width_back(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    let stored = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| {
            serde_json::to_value(&s.prefs.store.read(cx).state).unwrap()
        })
    };
    let before = stored(&view, cx);
    let panel = cx.debug_bounds("computers-panel").unwrap();
    for enter in ["computers-panel-screen", "computers-panel-widen"] {
        click(cx, enter);
        let wide = cx.debug_bounds("computers-panel").unwrap();
        assert!(wide.size.width > panel.size.width + px(150.), "{enter}");
        assert!(view.read_with(cx, |s, cx| s.panes.read(cx).right_wide()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        assert_eq!(cx.debug_bounds("computers-panel"), Some(panel), "{enter}");
        assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
    }
    assert_eq!(
        stored(&view, cx),
        before,
        "a borrowed width is not a choice"
    );
    // Files are read beside the chat, never at the wide width.
    click(cx, "computers-panel-widen");
    click(cx, "computers-panel-tile-local");
    assert_eq!(
        cx.debug_bounds("computers-panel").unwrap().size.width,
        panel.size.width
    );
}

#[gpui::test]
fn files_of_any_computer_open_beside_the_same_chat(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let chat = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let sessions = s.agent.sessions.read(cx);
            (
                sessions.context().clone(),
                sessions.shown_for_test(),
                s.agent.launcher.read(cx).is_cloud_target(),
            )
        })
    };
    for style in [ComputersPanel::OnePage, ComputersPanel::TwoLevels] {
        change(&view, cx, move |p| p.experimental.computers_panel = style);
        click(cx, "toggle-right-sidebar");
        if style == ComputersPanel::TwoLevels {
            click(cx, "computers-panel-back");
        }
        let before = chat(&view, cx);
        click(cx, "computers-panel-tile-project-2");
        click(cx, "inspector-tab-files");
        assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))), "{style:?}");
        assert_eq!(
            opened(&view, cx),
            Some(WorkspaceTarget::Cloud("project-2".into()))
        );
        assert_eq!(streamed(&view, cx), None);
        settle_cloud(&view, cx, "the other computer's files", &|s, cx| {
            s.hosted_project(cx).as_deref() == Some("project-2")
                && s.explorer
                    .session
                    .read(cx)
                    .workspace()
                    .is_some_and(|ws| ws.agent_target().is_some_and(|t| t.project == "project-2"))
        });
        assert!(
            view.read_with(cx, |s, cx| s.dialog_names(cx).is_empty()),
            "nothing asks"
        );
        assert_eq!(chat(&view, cx), before, "the chat never notices");
        click(cx, "inspector-tab-screen");
        assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
        click(cx, "inspector-tab-files");
        assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))));
        if style == ComputersPanel::TwoLevels {
            click(cx, "computers-panel-back");
        }
        click(cx, "computers-panel-tile-local");
        assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
        assert!(matches!(opened(&view, cx), Some(WorkspaceTarget::Local(_))));
        assert_eq!(chat(&view, cx), before);
        click(cx, "inspector-computer-identity");
    }
}

#[gpui::test]
fn a_folder_opened_here_never_moves_the_chat_and_the_other_way_round(cx: &mut TestAppContext) {
    use crate::app::agent_bench::LauncherEvent;
    use po_client::application::account::wake_policy::WakeReason;
    let (view, cx) = computers(cx);
    let (_dir, chat_root) = folder(&[("a.md", "a")]);
    let (_other, other_root) = folder(&[("c.md", "c")]);
    let choose = |view: &Entity<Shell>, cx: &mut VisualTestContext, root: &std::path::Path| {
        let root = root.to_owned();
        view.update_in(cx, |s, w, cx| {
            s.agent_launcher_event(&LauncherEvent::SelectLocalFolder { root }, w, cx)
        });
        cx.run_until_parked();
        draw(cx);
    };
    let window_root = |view: &Entity<Shell>, cx: &mut VisualTestContext, root: &std::path::Path| {
        let root = root.to_owned();
        settle_cloud(view, cx, "the folder on the right", &|s, cx| {
            s.workspace_root(cx).as_deref() == Some(root.as_path())
        });
    };
    // Until it is opened for the first time, the right side starts at the chat.
    choose(&view, cx, &chat_root);
    window_root(&view, cx, &chat_root);
    click(cx, "toggle-right-sidebar");
    assert_eq!(
        opened(&view, cx),
        Some(WorkspaceTarget::Local(chat_root.clone()))
    );
    // The chat goes to another folder, then to a Cloud computer. It is ready to
    // work there, and the files in view are the same.
    choose(&view, cx, &other_root);
    view.read_with(cx, |s, cx| {
        assert!(s.active_context(cx).matches_local(&other_root));
        assert_eq!(s.agent.bench.read(cx).root(), Some(&other_root));
        assert_eq!(s.workspace_root(cx).as_ref(), Some(&chat_root));
    });
    let card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.insert_saved_cloud_for_test("project-1", "run-1", "Report");
            cx.notify();
            card
        })
    });
    view.update_in(cx, |s, w, cx| {
        s.agent
            .sidebar
            .update(cx, |side, cx| side.show_card(&card, None, w, cx));
    });
    cx.run_until_parked();
    assert_eq!(chat_machine(&view, cx), cloud(1));
    view.update_in(cx, |s, w, cx| {
        s.wake_cloud_compute("project-1".into(), WakeReason::Submit, w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(
        opened(&view, cx),
        Some(WorkspaceTarget::Local(chat_root.clone()))
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_root(cx).as_ref(), Some(&chat_root));
        assert_eq!(s.explorer.session.read(cx).switching_target(), None);
        assert!(s.hosted_project(cx).is_none(), "woken, not opened here");
    });

    // The name beside the title brings the chat's computer here, with its folder.
    choose(&view, cx, &other_root);
    view.update_in(cx, |s, w, cx| s.look_at_chat_computer(w, cx));
    cx.run_until_parked();
    window_root(&view, cx, &other_root);
    assert_eq!(
        opened(&view, cx),
        Some(WorkspaceTarget::Local(other_root.clone()))
    );
    // Each computer keeps the folder it had here.
    choose(&view, cx, &chat_root);
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    click(cx, "computers-panel-tile-local");
    window_root(&view, cx, &other_root);
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    view.read_with(cx, |s, cx| {
        assert!(s.active_context(cx).matches_local(&chat_root));
    });
}

#[gpui::test]
fn a_file_the_chat_names_opens_from_the_chats_own_folder(cx: &mut TestAppContext) {
    use crate::app::agent_bench::LauncherEvent;
    use crate::features::agent_bench::AgentBenchEvent;
    let (view, cx) = computers(cx);
    let (_dir, root) = folder(&[("a.md", "alpha")]);
    let chat = root.clone();
    view.update_in(cx, |s, w, cx| {
        s.agent_launcher_event(&LauncherEvent::SelectLocalFolder { root: chat }, w, cx)
    });
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    let event = AgentBenchEvent::OpenAgentFile {
        root: root.clone(),
        path: "a.md".into(),
    };
    view.update_in(cx, |s, w, cx| s.agent_bench_event(&event, w, cx));
    settle_cloud(&view, cx, "the named file", &|s, cx| {
        s.files(cx)
            .opened()
            .is_some_and(|(_, path)| path == std::path::Path::new("a.md"))
    });
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(opened(&view, cx), Some(WorkspaceTarget::Local(root)));
    assert!(view.read_with(cx, |s, cx| s.sidebar.read(cx).is(Surface::Preview)));
}

#[gpui::test]
fn a_computer_that_leaves_takes_only_its_own_side(cx: &mut TestAppContext) {
    use crate::app::project_actions::ActionsEvent;
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    let context = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| s.active_context(cx).clone())
    };
    let before = context(&view, cx);
    view.update_in(cx, |s, w, cx| {
        let event = ActionsEvent::CloudDeleted {
            project: "project-2".into(),
        };
        s.project_actions_event(&event, w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert!(matches!(opened(&view, cx), Some(WorkspaceTarget::Local(_))));
    assert_eq!(context(&view, cx), before);
}

/// A list that is being read again, or could not be read, names nobody: that is
/// not a computer leaving.
#[gpui::test]
fn a_list_being_read_again_leaves_the_right_side_alone(cx: &mut TestAppContext) {
    use crate::features::cloud::CatalogState;
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    let list = |view: &Entity<Shell>, state: CatalogState, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            let catalog = s.cloud.read(cx).catalog.clone();
            catalog.update(cx, |c, cx| {
                c.state = state;
                cx.notify();
            });
        });
        cx.run_until_parked();
        draw(cx);
    };
    let CatalogState::Ready(all) =
        view.read_with(cx, |s, cx| s.cloud.read(cx).catalog.read(cx).state.clone())
    else {
        panic!("the six computers are listed")
    };
    for state in [CatalogState::Loading, CatalogState::Failed] {
        list(&view, state, cx);
        assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))));
    }
    list(&view, CatalogState::Ready(all.clone()), cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))));
    let without = all.into_iter().filter(|c| c.id != "project-2").collect();
    list(&view, CatalogState::Ready(without), cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
}

/// The person's other computer, not one of ours: the same promise.
#[gpui::test]
fn files_of_my_other_computer_open_beside_the_same_chat(cx: &mut TestAppContext) {
    use po_client::server_access::connections::ServerConnections;
    use po_server_runtime::testing::{ACCOUNT, DEVICE, FOLDER, fake};
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|_, cx| crate::features::flags::open_personal_computers_rollout(cx));
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(cloud_project_responder());
    po_client::cloud_access::account::relogin(&broker, ACCOUNT);
    view.update(cx, |s, cx| {
        s.session
            .project
            .update(cx, |p, _| p.record.fixture = false)
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    enable(&view, cx, true);
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    let (_temp, root) = folder(&[("from-windows.txt", "example")]);
    let servers = ServerConnections::new(fake(root));
    let devices = |online: bool| {
        po_client::application::computers::parse_catalog(&serde_json::json!({"devices": [{
            "id": DEVICE, "name": "Office PC", "platform": "windows", "online": online,
            "state": "active", "folders": [{
                "id": FOLDER, "name": "notes", "state": "active", "capabilities": ["folder.read"]
            }]
        }]}))
        .unwrap()
    };
    let install = |devices, cx: &mut VisualTestContext| {
        let servers = servers.clone();
        cx.update(|_, cx| {
            crate::features::computers::global(cx)
                .update(cx, |c, cx| c.install(servers, devices, cx))
        });
        cx.run_until_parked();
        draw(cx);
    };
    install(devices(true), cx);
    // Finish opening the local folder before snapshotting the chat. Otherwise
    // the asynchronous initial home-folder load can race the remote drawer.
    let (_local, chat_root) = folder(&[("local.txt", "here")]);
    view.update_in(cx, |s, w, cx| {
        let event = crate::app::agent_bench::LauncherEvent::SelectLocalFolder {
            root: chat_root.clone(),
        };
        s.agent_launcher_event(&event, w, cx);
    });
    settle_cloud(&view, cx, "local chat folder", &|s, cx| {
        s.active_context(cx).matches_local(&chat_root)
            && s.workspace_root(cx).as_ref() == Some(&chat_root)
    });
    let machine = Machine::remote(DEVICE);
    let chat = view.read_with(cx, |s, cx| {
        (
            s.agent.sessions.read(cx).shown().map(str::to_owned),
            s.active_context(cx).clone(),
        )
    });
    if look(&view, cx).is_none() {
        command(&view, cx, Command::ToggleRightSidebar);
    }
    view.update(cx, |s, cx| {
        s.sidebar
            .update(cx, |side, cx| side.look_at_files(machine.clone(), cx))
    });
    settle_cloud(&view, cx, "the other computer's files", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .workspace()
            .is_some_and(|w| w.matches_remote(DEVICE, FOLDER))
    });
    let settled = |view: &Entity<Shell>, cx: &mut VisualTestContext, at: &str| {
        cx.run_until_parked();
        draw(cx);
        assert_eq!(
            look(view, cx),
            Some(Look::Drawer(Machine::remote(DEVICE))),
            "{at}"
        );
        view.read_with(cx, |s, cx| {
            let sessions = s.agent.sessions.read(cx);
            assert_eq!(sessions.active_machine(), Machine::Local, "{at}");
            assert_eq!(sessions.shown(), chat.0.as_deref(), "{at}");
            assert_eq!(s.active_context(cx), &chat.1, "{at}");
        });
    };
    settled(&view, cx, "opened");
    // Offline is not gone. Taken off the account is.
    install(devices(false), cx);
    settled(&view, cx, "offline");
    install(devices(true), cx);
    settled(&view, cx, "back online");
    install(Vec::new(), cx);
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(chat_machine(&view, cx), Machine::Local);
}

#[gpui::test]
fn turning_the_mode_off_gives_the_right_side_back_to_the_chat(cx: &mut TestAppContext) {
    use crate::features::settings::WorkspaceView;
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    // The IDE view and back: the same files, beside the same chat.
    let context = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| s.active_context(cx).clone())
    };
    let before = context(&view, cx);
    for next in [WorkspaceView::Files, WorkspaceView::Agent] {
        command(&view, cx, Command::SetWorkspaceView(next));
        cx.run_until_parked();
        draw(cx);
    }
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))));
    assert_eq!(context(&view, cx), before);

    enable(&view, cx, false);
    view.read_with(cx, |s, cx| {
        let side = s.sidebar.read(cx);
        assert_eq!(side.own_place(cx), None);
        assert_eq!(side.place(cx).unwrap().0, Machine::Local);
        assert_eq!(side.hosted_project(cx), None);
        assert_eq!(s.explorer.session.read(cx).switching_target(), None);
    });
    assert_eq!(context(&view, cx), before);
}

/// The page that covered the window is gone from this mode: at the start, after
/// the introduction, from the shortcut and from every command.
#[gpui::test]
fn nothing_ever_covers_the_window_with_the_computers(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    for style in [ComputersPanel::OnePage, ComputersPanel::TwoLevels] {
        change(&view, cx, move |p| p.experimental.computers_panel = style);
        let covered = |cx: &mut VisualTestContext, at: &str| {
            cx.run_until_parked();
            draw(cx);
            assert!(!has(cx, "device-home"), "{style:?} {at}");
            assert!(has(cx, "agent-sidebar-device-local"), "{style:?} {at}");
            assert!(has(cx, "launcher-composer-input"), "{style:?} {at}");
        };
        enter_ade_startup(&view, cx);
        covered(cx, "start");
        for shortcut in ["alt-s", "alt-s"] {
            cx.simulate_keystrokes(shortcut);
            covered(cx, shortcut);
        }
        command(&view, cx, Command::ToggleOverview);
        covered(cx, "command");
        view.update_in(cx, |s, w, cx| s.show_overview(w, cx));
        covered(cx, "direct");
        assert!(!view.read_with(cx, |s, _| s.agent.overview.open()));
        if view.read_with(cx, |s, cx| s.sidebar.read(cx).open(cx)) {
            command(&view, cx, Command::ToggleRightSidebar);
        }
    }
}

pub(super) fn resize_wall(view: &Entity<Shell>, cx: &mut VisualTestContext, width: f32) {
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            let mut stored = p.stored();
            stored.right_width = width;
            p.restore(stored, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn device_wall_fits_tracks_and_does_not_flicker_at_the_boundary(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    click(cx, "toggle-right-sidebar");
    for (width, columns) in [
        (320., 2),
        (395., 2),
        (450., 2),
        (510., 2),
        (535., 3),
        (510., 3),
        (480., 2),
        (535., 3),
        (640., 3),
    ] {
        resize_wall(&view, cx, width);
        let panel = cx.debug_bounds("computers-panel-wall").unwrap();
        let first = tile(cx, "local").unwrap();
        let mut tiles = vec![first];
        for i in 1..=6 {
            let next = tile(cx, &format!("project-{i}")).unwrap();
            assert!(next.left() >= panel.left() && next.right() <= panel.right());
            assert!(next.size.width >= px(132.));
            assert!((next.size.width - first.size.width).abs() <= px(1.));
            assert!(
                tiles.iter().all(|t| !t.intersects(&next)),
                "overlap at {width} with {next:?} among {tiles:?}"
            );
            tiles.push(next);
        }
        let row: Vec<_> = tiles.iter().filter(|t| t.top() == first.top()).collect();
        assert_eq!(row.len(), columns, "sidebar width {width}");
        let margins = (
            first.left() - panel.left(),
            panel.right() - row.iter().map(|t| t.right()).max().unwrap(),
        );
        assert!((margins.0 - margins.1).abs() <= px(1.));
    }
}

#[gpui::test]
fn device_wall_resizes_live_and_reverses_from_the_visible_frame(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    click(cx, "toggle-right-sidebar");
    resize_wall(&view, cx, 450.);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let width = |cx: &mut VisualTestContext| tile(cx, "local").unwrap().size.width;
    let narrow = width(cx);
    resize_wall(&view, cx, 500.);
    let before = width(cx);
    assert!(before > narrow);
    resize_wall(&view, cx, 535.);
    assert_eq!(width(cx), before);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(40));
    draw(cx);
    let midway = width(cx);
    assert!(midway < before && midway > px(161.));
    resize_wall(&view, cx, 500.);
    assert_eq!(width(cx), midway);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(240));
    draw(cx);
    assert_eq!(width(cx), before);
    click(cx, "computers-panel-tile-project-2");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
}

const LOOKS: [DeviceWall; 3] = [DeviceWall::Pictures, DeviceWall::Rows, DeviceWall::Overlay];

#[gpui::test]
fn every_look_keeps_each_device_whole_and_opens_it(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    phones_supported(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels;
        p.experimental.iphone_mirroring = true;
    });
    // Tall enough for every look: a cell below the fold has no hit area.
    cx.simulate_resize(size(px(1440.), px(2000.)));
    click(cx, "toggle-right-sidebar");
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |side, cx| side.lab_phone(None, cx))
    });
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        for width in [320., 535., 640.] {
            resize_wall(&view, cx, width);
            let panel = cx.debug_bounds("computers-panel-wall").unwrap();
            let mut cells: Vec<_> = ["local".to_owned()]
                .into_iter()
                .chain((1..=6).map(|i| format!("project-{i}")))
                .map(|key| tile(cx, &key).unwrap())
                .collect();
            for id in ["computers-panel-phone", "computers-panel-add"] {
                cells.push(cx.debug_bounds(id).unwrap());
            }
            for (i, cell) in cells.iter().enumerate() {
                let at = format!("{look_:?} at {width}, cell {i}");
                assert!(cell.left() >= panel.left() && cell.right() <= panel.right(), "{at}");
                assert!(cells[..i].iter().all(|c| !c.intersects(cell)), "{at}");
            }
            if look_ == DeviceWall::Rows {
                cells.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
                assert!(cells.windows(2).all(|c| c[0].bottom() < c[1].top()));
            }
            // What can be added comes last.
            let add = cells.last().unwrap();
            assert!(cells.iter().all(|c| c.top() <= add.top() + px(0.5)));
            click(cx, "computers-panel-tile-project-2");
            assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
            click(cx, "computers-panel-back");
        }
    }
}

#[gpui::test]
fn an_agent_that_waits_can_be_answered_from_the_page(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    let card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.insert_saved_cloud_for_test("project-2", "run-1", "Send mail");
            sessions.mark_for_test(&card, crate::app::sessions::Mark::Waiting);
            cx.notify();
            card
        })
    });
    cx.simulate_resize(size(px(1440.), px(1600.)));
    click(cx, "toggle-right-sidebar");
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        let shown = |view: &Entity<Shell>, cx: &VisualTestContext| {
            view.read_with(cx, |s, cx| {
                s.agent.sessions.read(cx).shown().map(str::to_owned)
            })
        };
        let before = shown(&view, cx);
        assert_ne!(before.as_deref(), Some(card.as_str()), "{look_:?}");
        let cell = tile(cx, "project-2").unwrap();
        let button = cx
            .debug_bounds("computers-panel-tile-project-2-view")
            .unwrap();
        assert!(button.top() >= cell.top() && button.bottom() <= cell.bottom());
        assert!(button.right() <= cell.right() + px(0.5));
        // Only one device asks for something.
        assert!(!has(cx, "computers-panel-tile-project-1-view"));
        click(cx, "computers-panel-tile-project-2-view");
        assert_eq!(shown(&view, cx).as_deref(), Some(card.as_str()), "{look_:?}");
        assert_eq!(look(&view, cx), Some(Look::Wall), "the page itself stays");
        draw(cx);
        assert!(!has(cx, "computers-panel-tile-project-2-view"), "it is open");
        let local = before.unwrap();
        view.update_in(cx, |s, w, cx| {
            s.agent
                .sidebar
                .update(cx, |side, cx| side.show_card(&local, None, w, cx));
        });
        cx.run_until_parked();
        draw(cx);
    }
}

#[gpui::test]
fn a_sleeping_computer_keeps_its_picture_and_can_be_woken(cx: &mut TestAppContext) {
    use po_client::application::computers::cloud::{ComputerState, ComputeStatus, Observation};
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 10, image::Rgba([200, 60, 60, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let computer = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let all = s.agent.sidebar.read(cx).computers(cx);
            all.into_iter().find(|c| c.key == "project-2").unwrap()
        })
    };
    view.update(cx, |s, cx| {
        let screen = s.cloud.read(cx).screen.clone();
        screen.update(cx, |s, cx| s.lab_last(cloud(2), png.get_ref(), cx));
    });
    cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx).update(cx, |s, cx| {
            s.lab_set_state(
                "project-2",
                ComputerState::Observed(Observation {
                    power: ComputeStatus::Asleep,
                    ..Default::default()
                }),
            );
            cx.notify();
        })
    });
    assert_eq!(computer(&view, cx).away, Some("ade.overview.glass.asleep"));
    view.read_with(cx, |s, cx| {
        let screen = s.cloud.read(cx).screen.read(cx);
        assert!(screen.last_picture(&cloud(2), 0., true, cx).is_some());
    });
    cx.simulate_resize(size(px(1440.), px(1600.)));
    click(cx, "toggle-right-sidebar");
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        let cell = tile(cx, "project-2").unwrap();
        let wake = cx
            .debug_bounds("computers-panel-tile-project-2-wake")
            .unwrap();
        assert!(wake.top() >= cell.top() && wake.bottom() <= cell.bottom(), "{look_:?}");
        assert!(has(cx, "computers-panel-tile-project-2-status"));
        assert!(!has(cx, "computers-panel-tile-local-wake"));
    }
}

#[gpui::test]
fn a_device_nobody_looked_at_shows_its_plate_until_its_own_picture(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    phones_supported(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels;
        p.experimental.iphone_mirroring = true;
    });
    cx.simulate_resize(size(px(1440.), px(2000.)));
    click(cx, "toggle-right-sidebar");
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |side, cx| side.lab_phone(None, cx))
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(32, 20)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        for (cell, picture) in [
            ("computers-panel-tile-local", "device-backdrop-local"),
            ("computers-panel-tile-project-2", "device-backdrop-project-2"),
            ("computers-panel-phone", "device-backdrop-phone"),
        ] {
            let cell = cx.debug_bounds(cell).unwrap();
            let picture = cx.debug_bounds(picture).unwrap_or_else(|| panic!("{picture}"));
            assert!(picture.left() >= cell.left() && picture.right() <= cell.right());
            assert!(picture.top() >= cell.top() && picture.bottom() <= cell.bottom());
        }
    }
    view.update(cx, |s, cx| {
        let screen = s.cloud.read(cx).screen.clone();
        screen.update(cx, |s, cx| s.lab_last(cloud(2), png.get_ref(), cx));
        s.sidebar
            .update(cx, |side, cx| side.lab_phone(Some(png.get_ref()), cx));
        cx.notify();
    });
    cx.run_until_parked();
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        assert!(!has(cx, "device-backdrop-project-2"), "{look_:?}");
        assert!(!has(cx, "device-backdrop-phone"), "{look_:?}");
        assert!(has(cx, "device-backdrop-local"), "{look_:?}");
    }
}

/// Its chats are from October; its screen was looked at three hours ago.
#[gpui::test]
fn looking_at_a_computer_counts_as_being_there(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    cx.simulate_resize(size(px(1440.), px(2000.)));
    click(cx, "toggle-right-sidebar");
    let recent = "computers-panel-tile-project-3-time-3h ago";
    assert!(!has(cx, recent));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(32, 20)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let looked = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            let screen = s.cloud.read(cx).screen.clone();
            screen.update(cx, |s, cx| s.lab_last(cloud(3), png.get_ref(), cx));
            cx.notify();
        });
        cx.run_until_parked();
    };
    looked(&view, cx);
    for look_ in LOOKS {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        assert!(has(cx, recent), "{look_:?}");
    }
    // The line below its large picture: a ring while it connects, then the
    // same time as on the tile.
    click(cx, "computers-panel-tile-project-3");
    let launcher = view.read_with(cx, |s, _| s.agent.launcher.clone());
    launcher.update(cx, |l, cx| {
        l.sync_cloud_attempts(&[("project-3".to_owned(), 1)], cx)
    });
    cx.run_until_parked();
    draw(cx);
    assert!(has(cx, "computers-panel-says-Connecting…"));
    assert!(has(cx, "computers-panel-turning"));
    launcher.update(cx, |l, cx| l.sync_cloud_attempts(&[], cx));
    looked(&view, cx);
    draw(cx);
    assert!(has(cx, "computers-panel-says-Idle · 3h ago"));
    assert!(!has(cx, "computers-panel-turning"));
}

#[gpui::test]
fn alone_this_computer_shows_what_else_could_be_there(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    phones_supported(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    enable(&view, cx, true);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels;
        p.experimental.iphone_mirroring = true;
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    if look(&view, cx).is_none() {
        command(&view, cx, Command::ToggleRightSidebar);
    }
    draw(cx);
    let alone = view.read_with(cx, |s, cx| s.agent.sidebar.read(cx).computers(cx).len());
    assert_eq!(alone, 1);
    let (cloud_offered, own_offered) = cx.update(|_, cx| {
        use crate::features::flags;
        (
            flags::cloud_setup_visible(cx),
            flags::personal_computers_available(cx),
        )
    });
    assert_eq!(has(cx, "computers-panel-add-cloud"), cloud_offered);
    assert_eq!(has(cx, "computers-panel-add-own"), own_offered);
    let kinds = cloud_offered || own_offered;
    assert_eq!(has(cx, "computers-panel-add-iphone"), kinds);
    assert_eq!(has(cx, "computers-panel-add"), !kinds, "one way or the other");
    // The other two looks always have the one button.
    for look_ in [DeviceWall::Rows, DeviceWall::Overlay] {
        change(&view, cx, move |p| p.experimental.device_wall = look_);
        assert!(has(cx, "computers-panel-add"), "{look_:?}");
        assert!(!has(cx, "computers-panel-add-iphone"), "{look_:?}");
    }
}

#[gpui::test]
fn two_levels_go_into_a_computer_and_back(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    click(cx, "toggle-right-sidebar");
    assert_eq!(look(&view, cx), Some(Look::Wall));
    assert!(!has(cx, "computers-panel-others"));
    assert!(!has(cx, "computers-panel-back"));
    let panel = cx.debug_bounds("computers-panel").unwrap();
    for key in ["local", "project-1", "project-6"] {
        let b = tile(cx, key).unwrap();
        assert!(b.left() >= panel.left() && b.right() <= panel.right());
    }
    click(cx, "computers-panel-tile-project-4");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(4))));
    assert!(cx.debug_bounds("computers-panel").unwrap().size.width > panel.size.width);
    assert!(!has(cx, "computers-panel-others"), "inside there is one");
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Wall));
    assert_eq!(streamed(&view, cx), None);
    assert_eq!(cx.debug_bounds("computers-panel"), Some(panel));
    click(cx, "computers-panel-tile-local");
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    click(cx, "computers-panel-back");
    assert_eq!(look(&view, cx), Some(Look::Wall));
    // Closing keeps the place.
    click(cx, "computers-panel-tile-project-4");
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(4))));
}

#[gpui::test]
fn the_choice_lives_under_the_sidebar_switch_and_changes_nothing_without_it(
    cx: &mut TestAppContext,
) {
    let (view, cx) = computers(cx);
    assert_eq!(
        view.read_with(cx, |s, cx| s.sidebar.read(cx).computers_panel()),
        Some(ComputersPanel::OnePage),
        "start from the saved one-page layout"
    );
    click(cx, "toggle-right-sidebar");
    let settings = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx
            .debug_bounds("experimental-switch-sidebarComputers")
            .is_none()
        {
            super::super::appearance_settings::click_appearance(cx, "advanced-style-tools");
        }
    };
    settings(&view, cx);
    assert!(!has(cx, "device-wall-rows"), "one page has no such page");
    let choice = sidebar_setting(cx, "computers-panel-twoLevels");
    cx.simulate_click(choice.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar_setting(cx, "device-wall-rows");
    cx.simulate_click(rows.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let prefs = &s.prefs.store.read(cx).state;
        assert_eq!(
            prefs.experimental.computers_panel,
            ComputersPanel::TwoLevels
        );
        assert_eq!(prefs.experimental.device_wall, DeviceWall::Rows);
        assert_eq!(
            s.sidebar.read(cx).computers_panel(),
            Some(ComputersPanel::TwoLevels)
        );
    });
    click(cx, "computers-panel-back");
    click(cx, "computers-panel-tile-project-2");
    enable(&view, cx, false);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.sidebar.read(cx).computers_panel(), None);
        assert!(!s.panes.read(cx).right_wide());
        assert_eq!(s.agent.overview.focused_machine(), None);
        assert!(!s.cloud.read(cx).screen.read(cx).in_home());
    });
    assert!(!has(cx, "computers-panel"));
    assert!(has(cx, "inspector-resource-row"), "the ordinary drawer");
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert!(has(cx, "toggle-right-sidebar-mark"));
    settings(&view, cx);
    assert!(!has(cx, "computers-panel-twoLevels"));
}

#[gpui::test]
fn the_shortcut_walks_the_right_side_without_covering_the_window(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    draw(cx);
    assert!(!has(cx, "device-home"));
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    draw(cx);
    let next = look(&view, cx).unwrap();
    assert!(matches!(next, Look::Screen(_)), "{next:?}");
    assert_eq!(chat_machine(&view, cx), Machine::Local);
}
