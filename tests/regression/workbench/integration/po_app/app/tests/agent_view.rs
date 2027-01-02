//! Puppy Two Agent-first View integration tests: the left sidebar (This Mac,
//! its Spaces and loose chats), always-live main Agent canvas, and on-demand
//! right Inspector Drawer (Files / Preview / Changes).
use super::*;
use core::prelude::v1::test;

#[path = "computers_panel.rs"]
mod computers_panel;
#[cfg(target_os = "macos")]
#[path = "iphone_drawer.rs"]
mod iphone_drawer;
#[path = "recent_groups.rs"]
mod recent_groups;
#[path = "sidebar_computers.rs"]
mod sidebar_computers;
#[path = "system_menu.rs"]
mod system_menu;
#[path = "window_panels.rs"]
mod window_panels;

/// Starts a Shell window and switches it into Puppy Two's Agent outer shell so
/// all Agent-view integration tests exercise the unified Agent shell directly.
fn setup_agent_view(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup(cx);
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

#[gpui::test]
fn first_chat_setup_previews_a_suggestion_until_a_chat_is_started(cx: &mut TestAppContext) {
    use crate::platform::local_agent_setup::{self as setup, companion::Presence};
    let (view, cx) = setup_agent_view(cx);
    let Some((id, selector)) = [
        ("cursor", "launcher-first-setup-cursor"),
        ("codex", "launcher-first-setup-codex"),
    ]
    .into_iter()
    .find(|(id, _)| {
        setup::route(id).is_some_and(|route| route.platforms.contains(&setup::platform()))
    }) else {
        return;
    };
    cx.update(|_, cx| {
        crate::features::local_agents::activation_store(cx).update(cx, |store, cx| {
            store.fixture_companions(vec![(id, Presence::Present)]);
            cx.notify();
        });
    });
    // The test discovery service reports all CLIs missing on a background worker.
    for _ in 0..200 {
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds(selector).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let button = cx.debug_bounds(selector).expect("first chat setup shortcut");
    assert!(button.top() >= cx.debug_bounds("launcher-composer-input").unwrap().bottom());
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("launcher-install").is_some());
    assert!(cx.debug_bounds("launcher-installing").is_none());
    cx.simulate_keystrokes("escape");
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.add_saved_session_for_test("Existing chat", None);
            cx.notify();
        });
        s.agent.launcher.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    assert!(cx.debug_bounds(selector).is_none());
}

/// Appearance also contains template authoring controls. GPUI can report a
/// painted button below the scroll clip, so bring it into the middle of
/// the page with real wheel events before sending the pointer click.
fn sidebar_setting(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    if selector.starts_with("experimental-left-sidebar-") {
        super::appearance_settings::click_appearance(cx, "appearance-sidebar");
    }
    let size = cx.update(|w, _| w.viewport_size());
    let center = point(size.width / 2., size.height / 2.);
    let locate = |cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing sidebar setting {selector}"))
    };
    let mut button = locate(cx);
    for _ in 0..4 {
        if button.bottom() <= size.height * 0.7 {
            break;
        }
        wheel_down(cx, center);
        cx.run_until_parked();
        draw(cx);
        button = locate(cx);
    }
    button
}

#[gpui::test]
fn sidebar_chats_fade_under_fixed_controls_only_while_more_rows_remain(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(500.)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = Default::default(),
                cx,
            )
        });
    });
    cx.run_until_parked();
    draw(cx);
    let frame = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    let surface = cx.debug_bounds("agent-sidebar-scroll-surface").unwrap();
    let heading = cx.debug_bounds("agent-sidebar-rail-header-local").unwrap();
    let footer = cx.debug_bounds("agent-sidebar-account-footer").unwrap();
    assert!(surface.top() < heading.bottom() && heading.bottom() <= frame.top());
    assert!(frame.bottom() <= footer.top() && surface.bottom() > footer.top());
    let fades = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let ground = cx.palette().sidebar;
            let painted = |angle: f32, y| {
                let sample = point(surface.center().x, y).scale(window.scale_factor());
                let gradient = gpui::linear_gradient(
                    angle,
                    gpui::linear_color_stop(crate::theme::alpha(ground, 1.), 0.),
                    gpui::linear_color_stop(crate::theme::alpha(ground, 0.78), 1.),
                );
                window.painted_quads().iter().any(|quad| {
                    quad.background == gradient
                        && quad.bounds.contains(&sample)
                        && quad.content_mask.bounds.contains(&sample)
                })
            };
            (
                painted(180., surface.top() + px(1.)),
                painted(0., surface.bottom() - px(1.)),
            )
        })
    };
    assert_eq!(fades(cx), (false, false), "short list");
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        for n in 0..22 {
            s.add_saved_session_for_test(&format!("Chat {n}"), None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(fades(cx), (false, true), "top");
    // The fade overlap cannot introduce extra space in front of a long list.
    let chats = cx
        .debug_bounds("agent-sidebar-heading-rail-chats-local")
        .unwrap();
    assert_eq!(chats.top(), frame.top());
    assert_eq!(chats.center().y - heading.center().y, px(34.));
    let first = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    assert!(first.top() >= frame.top());
    let wheel = |cx: &mut VisualTestContext, dy: Pixels| {
        cx.simulate_event(ScrollWheelEvent {
            position: frame.center(),
            delta: ScrollDelta::Pixels(point(px(0.), dy)),
            ..Default::default()
        });
        cx.run_until_parked();
        draw(cx);
    };
    wheel(cx, frame.top() - first.center().y - px(5.));
    assert_eq!(fades(cx), (true, true), "middle");
    let row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    assert!(row.center().y < frame.top() && row.center().y > surface.top());
    assert_eq!(
        cx.debug_bounds("agent-sidebar-rail-header-local"),
        Some(heading)
    );
    assert_eq!(
        cx.debug_bounds("agent-sidebar-account-footer"),
        Some(footer)
    );
    let selected = sessions.read_with(cx, |s, _| s.shown_for_test());
    cx.simulate_click(
        point(frame.right() - px(55.), row.center().y),
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(sessions.read_with(cx, |s, _| s.shown_for_test()), selected);
    for _ in 0..5 {
        wheel(cx, px(-400.));
    }
    assert_eq!(fades(cx), (true, false), "bottom");
    let last = cx.debug_bounds("agent-sidebar-row-21").unwrap();
    assert!(last.bottom() <= frame.bottom());
    wheel(cx, px(2000.));
    assert_eq!(fades(cx), (false, true), "returned to top");
    assert_eq!(cx.debug_bounds("agent-sidebar-row-0"), Some(first));
}

#[gpui::test]
fn the_ade_view_opens_on_the_computer_grid(cx: &mut TestAppContext) {
    use crate::features::settings::LeftSidebarLayout;
    let (view, cx) = setup_agent_view(cx);
    // What a fresh install, or one that kept the old default, opens on.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::default(),
                cx,
            )
        })
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::ComputerGrid
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_some());
    assert!(cx.debug_bounds("agent-sidebar-grid-machine-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-overview").is_none());
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_none());
    command(&view, cx, Command::ToggleOverview);
    assert!(!view.read_with(cx, |s, _| s.agent.overview.open()));
}

#[gpui::test]
fn overview_round_trip_keeps_the_draft_and_drawer_and_never_captures_on_entry(
    cx: &mut TestAppContext,
) {
    cx.update(crate::features::flags::enable_overview_fixture);
    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::ComputerGrid;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));
    command(&view, cx, Command::ToggleFiles);
    let initial = view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
        (
            s.agent.sessions.read(cx).shown().unwrap().to_owned(),
            s.frame.layout.auxiliary.w,
        )
    });
    let click = |cx: &mut VisualTestContext, id| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    let previous_focus =
        view.read_with(cx, |s, cx| s.panes.read(cx).focus(panes::Side::End).clone());
    cx.update(|w, cx| previous_focus.focus(w, cx));
    command(&view, cx, Command::ToggleOverview);
    assert!(cx.debug_bounds("ade-overview-grid").is_some());
    assert!(cx.debug_bounds("ade-overview-add").is_some());
    assert!(cx.debug_bounds("inspector-drawer-header").is_none());
    assert!(
        cx.debug_bounds("agent-sidebar-machine-empty-local")
            .is_none()
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.update(|w, _| assert!(!previous_focus.is_focused(w)));
    view.read_with(cx, |s, cx| {
        assert!(
            s.agent.overview.open(),
            "Escape at the wall is not navigation"
        );
        assert!(s.panes.read(cx).right().open, "saved drawer preference");
        assert!(!s.right_shows(Surface::Files, cx));
        assert!(!s.sidebar.read(cx).needs_cloud_compute(cx));
        assert!(!s.agent.bench.read(cx).content_visible());
    });
    // The chat no longer carries an overview button; the sidebar owns it.
    assert!(cx.debug_bounds("ade-overview-toggle").is_none());
    click(cx, "agent-sidebar-overview");
    // The physical computer is a location, not a monitor waiting for power.
    assert_eq!(
        cx.debug_bounds("ade-overview-here").unwrap(),
        cx.debug_bounds("ade-overview-screen-local").unwrap()
    );
    // Clicking a screen tile in Home zooms only Home's screen surface without leaving Home.
    click(cx, "ade-overview-screen-local");
    assert!(cx.debug_bounds("ade-overview-focus").is_some());
    assert!(cx.debug_bounds("ade-home-screen-actions").is_none());
    assert!(cx.debug_bounds("ade-overview-focus-chat").is_none());
    assert!(cx.debug_bounds("ade-home-screen-transition").is_none());
    assert!(cx.debug_bounds("cloud-screen-toolbar").is_none());
    assert!(cx.debug_bounds("ade-overview-here").is_some());
    assert!(cx.debug_bounds("inspector-tab-files").is_none());
    view.read_with(cx, |s, cx| {
        assert!(s.agent.overview.open());
        assert_eq!(
            s.agent.overview.focused_machine(),
            Some(&crate::app::sessions::Machine::Local)
        );
        let screen = s.cloud.read(cx).screen.read(cx);
        assert!(screen.bound_machine().is_none() && !screen.has_live_frame());
    });
    // Back to grid stays in Home; clicking the computer icon in the left rail enters it.
    click(cx, "ade-overview-back-grid");
    assert!(cx.debug_bounds("ade-overview-grid").is_some());
    click(cx, "agent-sidebar-grid-machine-local");
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    assert!(cx.debug_bounds("ade-overview-flight").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open());
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(initial.0.as_str()));
        assert_eq!(s.frame.layout.auxiliary.w, initial.1);
        assert!(s.right_shows(Surface::Files, cx));
        let screen = s.cloud.read(cx).screen.read(cx);
        assert!(screen.bound_machine().is_none() && !screen.has_live_frame());
    });
    command(&view, cx, Command::ToggleOverview);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-focus").is_some());
    assert!(cx.debug_bounds("inspector-tab-files").is_none());
    command(&view, cx, Command::ToggleOverview);
    assert!(cx.debug_bounds("ade-overview-focus").is_some());
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Files),
    );
    assert!(!view.read_with(cx, |s, _| s.agent.overview.open()));
}

#[gpui::test]
fn overview_drawer_resize_is_independent_of_the_ide_agent_column(cx: &mut TestAppContext) {
    use crate::features::settings::WorkspaceView;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1500.), px(800.)));
    command(&view, cx, Command::ToggleRightSidebar);
    let width =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.panes.read(cx).right().width);
    assert_eq!(width(cx), theme::pane::DEFAULT_ADE_DRAWER_WIDTH);
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.resize_by_keyboard(panes::Side::End, panes::ResizeIntent::Decrease, false, cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
    let resized = width(cx);
    assert!(resized > theme::pane::DEFAULT_ADE_DRAWER_WIDTH);
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    assert_eq!(width(cx), theme::pane::DEFAULT_RIGHT_SIDEBAR_WIDTH);
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
    assert_eq!(width(cx), resized);
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
}

#[gpui::test]
fn this_mac_opens_files_even_for_screen_requests_and_edge_reopen(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let check = |cx: &mut VisualTestContext| {
        draw(cx);
        assert!(cx.debug_bounds("inspector-tab-files").is_some());
        for id in [
            "inspector-tab-screen",
            "cloud-screen-stage",
            "cloud-screen-power",
        ] {
            assert!(cx.debug_bounds(id).is_none(), "unexpected {id}");
        }
        view.read_with(cx, |s, cx| {
            assert!(s.right_shows(Surface::Files, cx));
            let screen = s.cloud.read(cx).screen.read(cx);
            assert!(!screen.entry_available(cx) && !screen.is_shown(cx));
            assert!(screen.bound_machine().is_none() && !screen.has_live_frame());
        });
    };
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |sb, cx| sb.open_screen(cx))
    });
    check(cx);
    command(&view, cx, Command::ToggleRightSidebar);
    view.update(cx, |s, cx| s.sidebar.update(cx, |sb, cx| sb.pulled_out(cx)));
    check(cx);
}

#[gpui::test]
fn overview_moves_one_screen_between_the_grid_and_the_drawer(cx: &mut TestAppContext) {
    use crate::features::cloud::{CatalogState, account};
    cx.update(crate::features::flags::enable_overview_fixture);
    let (view, cx) = setup_agent_view(cx);
    let (broker, browser, _live) = po_client::cloud_access::account::responding_live_account_fixture(
        with_catalog(cloud_project_responder()),
    );
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::ComputerGrid;
                    p.experimental.cloud_workspace = true;
                    p.experimental.cloud_computer_screen = true;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(
        &view,
        cx,
        "overview computers",
        &|s, cx| matches!(s.cloud.read(cx).catalog.read(cx).state, CatalogState::Ready(ref entries) if !entries.is_empty()),
    );
    // Entering a computer from Home preserves the shared pane state.
    command(&view, cx, Command::ToggleOverview);
    let cloud = cx.debug_bounds("agent-sidebar-grid-machine-project-a").unwrap();
    cx.simulate_click(cloud.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| assert!(!s.panes.read(cx).right().open));
    view.update(cx, |s, cx| s.sidebar.update(cx, |sb, cx| sb.open_screen(cx)));
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    cx.simulate_click(local.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Files, cx)));
    cx.update(|_, cx| cx.set_reduce_motion(false));
    command(&view, cx, Command::ToggleOverview);
    let tile = cx.debug_bounds("ade-overview-screen-project-a").unwrap();
    // Explicit machine selection in the left sidebar enters the computer and runs the shared flight.
    let rail_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .unwrap();
    cx.simulate_click(rail_tile.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Screen, cx)));
    let flight = cx
        .debug_bounds("ade-overview-flight")
        .expect("forward flight");
    let header = cx.debug_bounds("inspector-drawer-header").unwrap();
    view.read_with(cx, |s, _| {
        let layout = s.frame.layout;
        assert_eq!(layout.editor.right(), layout.auxiliary.x);
        assert!(header.left() >= px(layout.auxiliary.x));
    });
    // Opening the cloud workspace may run many frames. Only advance the
    // animation clock after checking that the first one starts on its tile.
    assert_eq!(flight, tile);
    cx.executor().advance_clock(MOTION_EARLY);
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-flight").unwrap().left() > tile.left());
    command(&view, cx, Command::ToggleOverview);
    draw(cx);
    assert!(
        cx.debug_bounds("ade-overview-flight").is_some(),
        "reverse flight"
    );
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-flight").is_none());
    // The physical location stays local while the selected computer is remote.
    let here = cx.debug_bounds("ade-overview-here").unwrap();
    assert_eq!(here, cx.debug_bounds("ade-overview-screen-local").unwrap());
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let local_rail = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    cx.simulate_click(local_rail.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-flight").is_none());
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    view.read_with(cx, |s, cx| {
        assert!(s.active_context(cx).machine().is_local());
        assert!(s.right_shows(Surface::Files, cx));
        assert!(!s.cloud.read(cx).screen_shown(cx));
    });
}

#[gpui::test]
fn overview_all_in_one_workbench_splits_chat_and_zooms_screens_independently(
    cx: &mut TestAppContext,
) {
    use crate::app::sessions::Machine;
    use crate::features::cloud::{CatalogState, account};
    cx.update(crate::features::flags::enable_overview_fixture);
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(820.)));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = std::sync::Arc::new(move |request| {
        if request.path.contains("/projects/")
            && !request.path.contains("/projects/project-a")
            && !request.path.contains("/projects/project-b")
        {
            return Ok(serde_json::json!({"code": 0, "data": [
                {"id": "project-a", "name": "Design Studio", "org_id": "org-personal", "updated_at": "2026-10-02T00:00:00Z"},
                {"id": "project-b", "name": "Build Box", "org_id": "org-personal", "updated_at": "2026-10-01T00:00:00Z"}
            ]}));
        }
        base(request)
    });
    let (broker, browser, _live) = po_client::cloud_access::account::responding_live_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::ComputerGrid;
                    p.experimental.cloud_workspace = true;
                    p.experimental.cloud_computer_screen = true;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(
        &view,
        cx,
        "all-in-one home computers",
        &|s, cx| matches!(s.cloud.read(cx).catalog.read(cx).state, CatalogState::Ready(ref entries) if entries.len() >= 2),
    );
    // Record a saved local conversation so it appears in Home's left sidebar list.
    let local_card = view.update(cx, |s, cx| {
        let local_root = std::env::temp_dir().join("po-home-all-in-one-local");
        let _ = std::fs::create_dir_all(&local_root);
        s.agent.sessions.update(cx, |sessions, cx| {
            let id = sessions.add_saved_session_for_test("Weekly summary", Some(local_root));
            cx.notify();
            id
        })
    });
    cx.run_until_parked();
    draw(cx);
    let saved_drawer_width = view.read_with(cx, |s, cx| s.panes.read(cx).right().width);
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };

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
    // 1. Open Home: full-width grid, left overview button retains native grid tile geometry.
    click(cx, "agent-sidebar-overview");
    let overview_tile = cx.debug_bounds("agent-sidebar-overview").unwrap();
    let local_tile = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    assert_eq!(overview_tile.size, local_tile.size);
    assert!(cx.debug_bounds("ade-overview-grid").is_some());
    view.read_with(cx, |s, _| {
        assert!(s.agent.overview.open());
        assert!(!s.agent.overview.showing_chat());
        assert_eq!(s.agent.overview.focused_machine(), None);
    });

    // 2. Clicking a Chat in the left sidebar stays in Home, opens Chat on the left/center,
    //    and pushes all computers into the right pane with an independent resize sash.
    click(cx, "agent-sidebar-row-0");
    view.read_with(cx, |s, cx| {
        assert!(s.agent.overview.open(), "opening a chat must stay in Home");
        assert!(s.agent.overview.showing_chat());
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(local_card.as_str()));
        assert!(s.active_context(cx).machine().is_local());
        assert!(s.frame.layout.editor.w >= theme::pane::MIN_MAIN_PANE_WIDTH);
        assert!(s.frame.layout.auxiliary.w >= theme::pane::MIN_RIGHT_SIDEBAR_WIDTH);
    });
    let grid_right = cx.debug_bounds("ade-overview-grid").unwrap();
    let sash = cx.debug_bounds("ade-overview-sash").unwrap();
    view.read_with(cx, |s, _| {
        assert!(grid_right.left() >= px(s.frame.layout.editor.right() - 1.));
        assert!((f32::from(sash.center().x) - s.frame.layout.editor.right()).abs() < 2.);
    });
    assert!(cx.debug_bounds("ade-home-locate-screen").is_none());
    assert!(cx.debug_bounds("ade-home-close-chat").is_some());
    assert!(cx.debug_bounds("ade-overview-screen-local").is_some());
    assert!(cx.debug_bounds("ade-overview-screen-project-a").is_some());
    assert!(cx.debug_bounds("ade-overview-screen-project-b").is_some());

    // Resizing Home's split sash updates Home's ratio without touching ContextDrawer's width.
    view.update(cx, |s, cx| {
        s.agent.overview.step_split(-48., 1000.);
        cx.notify();
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.agent.overview.split_ratio().is_some());
        assert_eq!(s.panes.read(cx).right().width, saved_drawer_width);
    });

    // 3. Clicking another computer's screen on the right zooms ONLY the right panel
    //    into that computer while keeping the Local Chat & ActiveContext untouched.
    let source = cx.debug_bounds("ade-overview-screen-project-a").unwrap();
    cx.update(|_, cx| cx.set_reduce_motion(false));
    click(cx, "ade-overview-screen-project-a");
    assert_eq!(cx.debug_bounds("ade-home-zooming-screen"), Some(source));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    let focus_bounds = cx.debug_bounds("ade-overview-focus").unwrap();
    let ribbon = cx.debug_bounds("ade-overview-ribbon").unwrap();
    assert!(cx.debug_bounds("ade-overview-mini-project-a").is_none());
    assert!(cx.debug_bounds("ade-overview-focus-chat").is_none());
    assert!(ribbon.bottom() <= cx.debug_bounds("ade-overview-focus-stage").unwrap().top());
    for id in ["ade-overview-mini-local", "ade-overview-mini-project-b"] {
        let tile = cx.debug_bounds(id).unwrap();
        assert!(
            tile.top() > ribbon.top() && tile.bottom() < ribbon.bottom(),
            "{id} must fit its picture and caption inside the scroll clip: {tile:?} in {ribbon:?}"
        );
    }
    view.read_with(cx, |s, cx| {
        assert!(s.agent.overview.open());
        assert!(s.agent.overview.showing_chat());
        assert_eq!(
            s.agent.overview.focused_machine(),
            Some(&Machine::cloud("project-a"))
        );
        assert!(s.active_context(cx).machine().is_local());
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(local_card.as_str()));
        assert!(focus_bounds.left() >= px(s.frame.layout.editor.right() - 1.));
    });

    // 4. A click swaps the large screen with a thumbnail above it, never the chat.
    click(cx, "ade-overview-mini-project-b");
    assert!(cx.debug_bounds("ade-overview-mini-project-b").is_none());
    assert!(cx.debug_bounds("ade-overview-mini-project-a").is_some());
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.overview.focused_machine(),
            Some(&Machine::cloud("project-b"))
        );
        assert!(s.active_context(cx).machine().is_local());
    });

    // A chat resource temporarily occupies the end pane. Neither route changes.
    let saved_ratio = view.read_with(cx, |s, _| s.agent.overview.split_ratio());
    command(&view, cx, Command::ToggleFiles);
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert!(cx.debug_bounds("ade-overview-focus").is_none());
    command(&view, cx, Command::Escape);
    assert!(cx.debug_bounds("ade-overview-focus").is_some());
    click(cx, "agent-sidebar-overview");
    assert!(cx.debug_bounds("ade-overview-focus").is_some());
    // Visit a different workspace. Home must restore the local chat, not the
    // computer we just visited, and independently restore project-b's screen.
    click(cx, "agent-sidebar-grid-machine-project-a");
    assert!(!view.read_with(cx, |s, _| s.agent.overview.open()));
    click(cx, "agent-sidebar-overview");
    view.read_with(cx, |s, cx| {
        assert!(s.agent.overview.showing_chat());
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(local_card.as_str()));
        assert!(s.active_context(cx).machine().is_local());
        assert_eq!(
            s.agent.overview.focused_machine(),
            Some(&Machine::cloud("project-b"))
        );
        assert_eq!(s.agent.overview.split_ratio(), saved_ratio);
        assert!(!s.sidebar.read(cx).needs_cloud_compute(cx));
    });

    // 5. The reverse motion starts where the monitor was. Screen selection stays on the right.
    cx.update(|_, cx| cx.set_reduce_motion(false));
    click(cx, "ade-overview-back-grid");
    assert!(cx.debug_bounds("ade-home-zooming-screen").is_some());
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-grid").is_some());
    view.read_with(cx, |s, _| {
        assert!(s.agent.overview.showing_chat());
        assert_eq!(s.agent.overview.focused_machine(), None);
    });
    click(cx, "ade-overview-screen-local");
    view.read_with(cx, |s, _| {
        assert_eq!(s.agent.overview.focused_machine(), Some(&Machine::Local));
    });

    // 6. Clicking Hide chat expands Home back to full-width while staying in Home.
    click(cx, "ade-home-close-chat");
    view.read_with(cx, |s, _| {
        assert!(s.agent.overview.open());
        assert!(!s.agent.overview.showing_chat());
        assert_eq!(s.agent.overview.focused_machine(), Some(&Machine::Local));
    });
    click(cx, "ade-overview-back-grid");
    assert!(cx.debug_bounds("ade-overview-grid").is_some());

    // 7. Only clicking a concrete computer icon in the left sidebar exits Home.
    click(cx, "agent-sidebar-grid-machine-project-a");
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open());
        assert_eq!(s.active_context(cx).machine(), &Machine::cloud("project-a"));
        assert_eq!(s.panes.read(cx).right().width, saved_drawer_width);
    });
}

#[gpui::test]
fn default_cloud_access_goes_from_sign_in_to_the_personal_machine_sheet(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use crate::features::settings::{LeftSidebarLayout, Page};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        assert!(!crate::features::flags::cloud_enabled(&s.prefs.store, cx));
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid,
                cx,
            )
        });
    });
    let add = |cx: &mut VisualTestContext| {
        let add = cx
            .debug_bounds("agent-sidebar-grid-add")
            .expect("add computer");
        cx.simulate_click(add.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    let (broker, browser, _control) = po_client::cloud_access::account::sign_in_fixture();
    cx.update(|_, cx| {
        account::install_fixture(broker, browser, cx);
        account::fixture_deployment(Default::default(), cx);
    });
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(account::Status::SignedOut)
    });
    add(cx);
    assert!(cx.debug_bounds("cloud-sign-in-dialog").is_some());
    view.read_with(cx, |s, cx| assert!(!crate::features::flags::cloud_enabled(&s.prefs.store, cx)));

    let creates = Arc::new(AtomicUsize::new(0));
    let seen = creates.clone();
    let responder = with_catalog(cloud_project_responder());
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(Arc::new(move |request| {
            if request.path == "/organizations/" {
                return Ok(serde_json::json!([
                    {"id":"me", "name":"Personal", "is_default":true, "can_create_projects":true},
                    {"id":"other", "name":"Read only", "can_create_projects":false}
                ]));
            }
            if request.method == "POST" && request.path.trim_end_matches('/') == "/projects" {
                seen.fetch_add(1, Ordering::SeqCst);
            }
            responder(request)
        }));
    cx.update(|_, cx| {
        account::install_fixture(broker, browser, cx);
        account::fixture_deployment(Default::default(), cx);
    });
    settle_cloud(&view, cx, "signed in", &|_, cx| account::has_account(cx));
    // Login completion can precede the public deployment response. Remember
    // the user's click without starting creation or dropping the dialog.
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("cloud-deployment-check").is_some());
    assert!(cx.debug_bounds("ade-new-cloud-machine").is_none());
    assert_eq!(creates.load(Ordering::SeqCst), 0);
    cx.update(|_, cx| {
        use po_client::application::deployment::{Deployment, DeploymentStatus};
        account::fixture_deployment(DeploymentStatus {
            snapshot: Deployment::discover("https://qubits-api.puppyone.ai/api/v1", 404, &serde_json::Value::Null),
            stale: false,
        }, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-add-personal").is_none());
    assert!(cx.debug_bounds("agent-sidebar-add-cloud").is_none());
    assert!(cx.debug_bounds("ade-new-cloud-machine").is_some());
    settle_cloud(
        &view,
        cx,
        "personal and read-only organizations",
        &|_, cx| {
            crate::features::cloud::global_machines_read(cx)
                .is_some_and(|m| m.organizations().len() == 2)
        },
    );
    assert!(cx.debug_bounds("ade-current-organization-me").is_some());
    assert!(cx.debug_bounds("ade-organization-other").is_none());
    view.read_with(cx, |s, cx| {
        assert!(!s.has_dialog("Task(Settings)", cx));
        assert!(
            s.dialogs
                .read(cx)
                .settings
                .read(cx)
                .page_available(Page::Plan, cx)
        );
    });
    let open_access = cx.debug_bounds("ade-new-machine-access").unwrap();
    cx.simulate_click(open_access.center(), Modifiers::none());
    draw(cx);
    cx.simulate_input("someone");
    let done = cx.debug_bounds("ade-new-machine-access-done").unwrap();
    cx.simulate_click(done.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-new-machine-invalid-email").is_some());
    cx.simulate_input("@example.com");
    draw(cx);
    assert!(cx.debug_bounds("ade-new-machine-invalid-email").is_none());
    let done = cx.debug_bounds("ade-new-machine-access-done").unwrap();
    cx.simulate_click(done.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("ade-workspace-invites").is_some());
    assert!(cx.debug_bounds("ade-new-machine-guest-0").is_none());
    for selector in ["ade-new-machine-guide", "ade-new-machine-guide-back"] {
        let b = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert_eq!(
            cx.debug_bounds("ade-add-copy").is_some(),
            selector == "ade-new-machine-guide"
        );
    }
    assert!(cx.debug_bounds("ade-new-machine-carousel").is_some());
    assert!(cx.debug_bounds("ade-workspace-invites").is_some());
    command(&view, cx, Command::Escape);
    assert_eq!(creates.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn computer_add_stays_visible_and_follows_account_and_cloud_setup(cx: &mut TestAppContext) {
    use po_client::cloud_access::account::{Status, sign_in_fixture};
    use crate::features::cloud::account;
    use crate::features::settings::{LeftSidebarLayout, Page};

    let (view, cx) = setup_agent_view(cx);
    let (broker, browser, _control) = sign_in_fixture();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        account::install_fixture(broker, browser, cx);
    });
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    let configure = |layout, cloud, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.left_sidebar_layout = layout;
                        p.experimental.cloud_workspace = cloud;
                        p.experimental.computer_mode = false;
                        p.automatic_computer_access = true;
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
    };
    let click_add = |selector: &'static str, cx: &mut VisualTestContext| {
        let tile = cx.debug_bounds(selector).expect("add computer tile");
        cx.simulate_click(tile.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    configure(LeftSidebarLayout::ComputerRail, false, cx);
    click_add("agent-sidebar-rail-add", cx);
    assert!(cx.debug_bounds("cloud-sign-in-dialog").is_some());
    command(&view, cx, Command::Escape);

    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed in", &|_, cx| account::has_account(cx));
    configure(LeftSidebarLayout::ComputerGrid, false, cx);
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
    assert!(add.left() >= local.right());
    assert_eq!(add.size, local.size);
    click_add("agent-sidebar-grid-add", cx);
    view.read_with(cx, |s, cx| {
        assert!(s.has_dialog("Task(Settings)", cx));
        let settings = s.dialogs.read(cx).settings.read(cx);
        assert!(settings.page_shown(Page::Account));
        assert!(!settings.page_available(Page::Experimental, cx));
        assert!(!s.prefs.store.read(cx).state.experimental.cloud_workspace);
    });
    assert!(cx.debug_bounds("settings-nav-Experimental").is_none());
    let switch = cx.debug_bounds("account-cloud-workspace").unwrap();
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |s, cx| {
        assert!(s.prefs.store.read(cx).state.experimental.cloud_workspace);
    });
    command(&view, cx, Command::Escape);
    click_add("agent-sidebar-grid-add", cx);
    assert!(cx.debug_bounds("ade-new-cloud-machine").is_some());
    command(&view, cx, Command::Escape);
    cx.update(|_, cx| crate::features::flags::close_personal_computers_rollout(cx));
    configure(LeftSidebarLayout::ComputerRail, true, cx);
    click_add("agent-sidebar-rail-add", cx);
    assert!(cx.debug_bounds("ade-new-machine-carousel").is_some());
    assert!(cx.debug_bounds("ade-new-machine-guide").is_none());
}

#[gpui::test]
fn agent_view_mounts_agent_sidebar_main_workbench_and_closed_inspector(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "# Hello Puppy Two\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    view.update(cx, |s, cx| {
        assert!(
            s.panes.read(cx).explorer().open,
            "left Agent sidebar is open by default"
        );
        assert!(
            !s.panes.read(cx).right().open,
            "right Inspector Drawer starts closed by default"
        );
        let wb = s.agent.bench.read(cx);
        assert!(
            wb.content_visible(),
            "main-canvas Agent workbench stays live even while the right drawer is closed"
        );
        assert!(
            !wb.global_tabs(cx).is_empty(),
            "main-canvas Agent workbench opens an initial thread tab"
        );
    });
    assert!(
        cx.debug_bounds("agent-sidebar").is_some(),
        "left Agent sidebar is painted"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-machine").is_some(),
        "the sidebar is headed by this computer"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "the first new chat is not listed until its first message goes out"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-new-thread").is_some(),
        "Create New button is painted in left Agent sidebar"
    );
    assert!(
        cx.debug_bounds("header-files").is_none(),
        "minimal Header has no Files clutter"
    );
    assert!(
        cx.debug_bounds("header-changes").is_none(),
        "minimal Header has no Changes clutter"
    );
    assert!(
        cx.debug_bounds("header-sign-in").is_none(),
        "minimal Header has no Sign in clutter"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-home").is_none(),
        "minimal left sidebar has no bottom All projects / Settings footer"
    );
    assert!(
        cx.debug_bounds("launcher-shell").is_none(),
        "minimal main canvas has no bottom Terminal / Chat history / Scan footer"
    );
}

/// Inspect the actual rounded tab fill, excluding the full-width drawer surface.
pub(super) fn drawer_tab_fill(
    cx: &mut VisualTestContext,
    tab: Bounds<Pixels>,
) -> Option<gpui::Background> {
    cx.update(|window, _| {
        let tab = tab.scale(window.scale_factor());
        window.painted_quads().iter().find_map(|quad| {
            (quad.bounds.contains(&tab.center())
                && quad.bounds.size.height == tab.size.height
                && quad.corner_radii.top_left > Default::default()
                && !quad.background.is_transparent())
                .then_some(quad.background)
        })
    })
}

fn click_drawer_control(cx: &mut VisualTestContext, selector: &'static str) {
    let button = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn first_chat_group_can_be_created_from_the_chats_heading(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = Default::default(),
                cx,
            );
        })
    });
    cx.run_until_parked();
    draw(cx);
    let count = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            s.agent
                .sessions
                .read(cx)
                .library()
                .session_groups_of(&crate::app::sessions::Machine::Local)
                .count()
        })
    };
    assert_eq!(count(cx), 0);
    click_drawer_control(cx, "agent-sidebar-new-group");
    assert_eq!(count(cx), 1);
}

#[gpui::test]
fn computer_settings_returns_to_chat_and_does_not_replace_the_saved_drawer(cx: &mut TestAppContext) {
    use crate::features::settings::LeftSidebarLayout;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid, cx)
        });
        s.sidebar.update(cx, |sidebar, cx| sidebar.collapse(cx));
    });
    draw(cx);
    let original_chat = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test());
    for _ in 0..2 {
        click_drawer_control(cx, "agent-sidebar-rail-more-wrap-local");
        click_drawer_control(cx, "agent-sidebar-inspect-settings");
    }
    click_drawer_control(cx, "inspector-settings-appearance");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("inspector-settings-back").is_some());
    click_drawer_control(cx, "inspector-settings-back");
    view.read_with(cx, |s, cx| {
        assert!(!s.sidebar.read(cx).open(cx));
        assert_eq!(s.agent.sessions.read(cx).shown_for_test(), original_chat);
    });

    command(&view, cx, Command::ToggleFiles);
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |sidebar, cx| sidebar.open_computer_appearance(cx));
    });
    draw(cx);
    click_drawer_control(cx, "inspector-appearance-back");
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Files, cx)));

    click_drawer_control(cx, "inspector-computer-more");
    click_drawer_control(cx, "inspector-menu-settings");
    click_drawer_control(cx, "inspector-computer-identity");
    view.update(cx, |s, cx| {
        assert!(!s.sidebar.read(cx).open(cx));
        s.sidebar.update(cx, |sidebar, cx| sidebar.toggle_agent(cx));
    });
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Files, cx)));
}

#[gpui::test]
fn inspector_drawer_toggles_files_preview_changes_and_auto_opens_on_file_open(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("hello.md");
    std::fs::write(&note, "# Hello\n\nAgent-first drive.\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| s.workspace_root(cx).is_some()) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "folder failed to open");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // This Mac has only Files in the resource switcher.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    let header_bounds = cx
        .debug_bounds("inspector-drawer-header")
        .expect("inspector drawer header");
    let computer_bounds = cx
        .debug_bounds("inspector-computer-identity")
        .expect("trailing computer toggle");
    let files_bounds = cx.debug_bounds("inspector-tab-files").expect("Files tab");
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    let device = cx.debug_bounds("inspector-device-computer").unwrap();
    let resources = cx.debug_bounds("inspector-resource-row").unwrap();
    assert!(drawer_tab_fill(cx, device).is_some());
    assert!(
        files_bounds.contains(
            &cx.debug_bounds("inspector-selected-resource")
                .unwrap()
                .center()
        )
    );
    assert!(drawer_tab_fill(cx, files_bounds).is_none());
    let more_bounds = cx
        .debug_bounds("inspector-computer-more")
        .expect("Computer actions overflow button");
    let search = cx
        .debug_bounds("ade-files-search-toggle")
        .expect("Files search");
    assert!(
        header_bounds.contains(&device.center())
            && device.right() < more_bounds.left()
            && more_bounds.right() <= computer_bounds.left()
            && header_bounds.right() - computer_bounds.right() <= px(12.),
        "row 1 keeps the device, overflow and collapse button together"
    );
    assert_eq!(computer_bounds.size.width, computer_bounds.size.height);
    let back = cx.debug_bounds("ade-files-nav-back").unwrap();
    let forward = cx.debug_bounds("ade-files-nav-forward").unwrap();
    assert!(resources.top() >= header_bounds.bottom());
    assert!(files_bounds.left() - resources.left() <= px(12.));
    assert!(
        files_bounds.right() < back.left()
            && back.right() <= forward.left()
            && forward.right() <= search.left()
    );
    for item in [files_bounds, back, forward, search] {
        assert!((item.center().y - resources.center().y).abs() <= px(0.5));
    }
    assert!(
        cx.debug_bounds("inspector-tab-changes").is_none()
            && cx.debug_bounds("inspector-tab-settings").is_none()
            && cx.debug_bounds("inspector-tab-preview").is_none(),
        "History/Changes and Settings live inside the `...` overflow menu rather than crowding Row 1"
    );

    // Opening `...` reveals History/Changes and Settings; clicking Settings
    // opens inline Computer Settings with its own return control.
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("inspector-menu-history").is_some(),
        "History/Changes item appears inside `...` menu"
    );
    assert!(cx.debug_bounds("inspector-menu-show-hidden").is_some());
    let settings_item = cx
        .debug_bounds("inspector-menu-settings")
        .expect("Settings item appears inside `...` menu");
    cx.simulate_click(settings_item.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::ComputerSettings, cx));
    });
    assert!(cx.debug_bounds("inspector-computer-settings").is_some());
    assert!(cx.debug_bounds("ade-files-search-toggle").is_none());
    assert!(
        cx.debug_bounds("ade-files-toolbar").is_none(),
        "Row 2 files bar only appears inside Files"
    );

    // Clicking History/Changes inside `...` switches to local Changes.
    let more_bounds = cx.debug_bounds("inspector-computer-more").unwrap();
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    let history_item = cx
        .debug_bounds("inspector-menu-history")
        .expect("History/Changes item inside `...` menu");
    cx.simulate_click(history_item.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });

    click_drawer_control(cx, "inspector-computer-more");
    click_drawer_control(cx, "inspector-menu-settings");
    command(&view, cx, Command::Escape);
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Git, cx)));

    // Changes has no file-layout actions or local screen activation.
    view.read_with(cx, |s, cx| {
        use crate::ui::appearance::ActiveAppearance as _;
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), cx.palette().sidebar);
    });
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-menu-settings").is_some());
    assert!(cx.debug_bounds("inspector-menu-view-grid").is_none());
    assert!(cx.debug_bounds("inspector-menu-show-hidden").is_none());
    assert!(cx.debug_bounds("inspector-menu-activate-screen").is_none());
    cx.simulate_keystrokes("escape");
    draw(cx);

    // Return to Files via the Files resource tab, then close.
    let files_tab = cx.debug_bounds("inspector-tab-files").unwrap().center();
    cx.simulate_click(files_tab, Modifiers::none());
    draw(cx);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
    });
    command(&view, cx, Command::ToggleFiles);
    view.update(cx, |s, cx| {
        assert!(!s.panes.read(cx).right().open);
    });

    // Opening a file via Explorer slides out the right drawer on nested Preview
    // inside Files, with a back-to-files breadcrumb bar.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("hello.md")), w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("context-preview-bar").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "nested file preview shows the Files breadcrumb return strip"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Preview, cx),
            "opening a file automatically slides out the right Preview inspector"
        );
    });
    click_drawer_control(cx, "inspector-computer-more");
    click_drawer_control(cx, "inspector-menu-settings");
    click_drawer_control(cx, "inspector-settings-back");
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Preview, cx)));
    let back = cx.debug_bounds("context-preview-back").unwrap().center();
    cx.simulate_click(back, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Files, cx),
            "clicking the preview back breadcrumb returns to the Files tree"
        );
    });

    // Re-open Preview, then switch to History and toggle closed.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("hello.md")), w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    command(&view, cx, Command::Changes);
    view.update(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });
    command(&view, cx, Command::Changes);
    view.update(cx, |s, cx| {
        assert!(!s.panes.read(cx).right().open);
    });

    // Opening a file referenced by an Agent (even with `:line` anchor) slides out Preview.
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::OpenAgentFile {
                root: dir.path().to_path_buf(),
                path: "hello.md:12".into(),
            },
            w,
            cx,
        );
    });
    cx.run_until_parked();
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Preview, cx),
            "clicking a file in an Agent transcript reveals it in the right Preview inspector"
        );
    });

    // Opening a web URL referenced by an Agent slides out the embedded Browser surface.
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::OpenAgentUrl(
                "http://localhost:3000/dashboard".into(),
            ),
            w,
            cx,
        );
    });
    cx.run_until_parked();
    view.update(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Browser, cx),
            "clicking a web URL in an Agent transcript opens the Right Sidebar Browser preview"
        );
    });
}

#[gpui::test]
fn every_tab_is_a_sidebar_row_and_no_tab_strip_shows(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    std::fs::write(root.join("notes.md"), "# Hello\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(root.clone()))
        });
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "opened folder", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
    });
    draw(cx);

    // The window starts on one new chat working in the home folder, not in
    // the project that opened.
    let home = crate::platform::paths::home_dir();
    let tabs = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)
    });
    assert_eq!(tabs.len(), 1, "{tabs:?}");
    assert!(tabs[0].launcher && tabs[0].root == home, "{tabs:?}");
    // Not sent yet, the new chat is the composer only: no row.
    let rows = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).rows_for_test());
    assert_eq!(rows, vec![]);
    let unsent = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| s.agent.sessions.read(cx).unsent_for_test())
    };
    assert_eq!(unsent(&view, cx), 1);

    // A tab the sidebar did not open joins the card shown, as a pane beside
    // the new chat; the global tabs never show a tab strip, only name bars.
    let group = tabs[0].group.expect("the new chat shows");
    view.update(cx, |s, cx| {
        let wb = s.agent.bench.clone();
        wb.update(cx, |wb, cx| {
            wb.new_launcher_tab(group, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
    let tabs_now = view.read_with(cx, |s, cx| s.agent.bench.read(cx).global_tabs(cx));
    assert_eq!(tabs_now.len(), 2, "{tabs_now:?}");
    assert!(tabs_now.iter().all(|t| t.group.is_some()), "both show: {tabs_now:?}");
    let rows = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).rows_for_test());
    assert_eq!(rows, vec![]);
    assert_eq!(unsent(&view, cx), 2);
    for tab in &tabs_now {
        let group = tab.group.unwrap();
        let header: &'static str = Box::leak(format!("workbench-header-{group}").into_boxed_str());
        let bar: &'static str = Box::leak(format!("workbench-pane-bar-{group}").into_boxed_str());
        assert!(cx.debug_bounds(header).is_none(), "no tab strip");
        assert!(cx.debug_bounds(bar).is_some(), "each pane has its name bar");
    }

    // A saved chat sleeps until clicked; showing it reopens it in a tab and
    // the untouched new chats left behind go.
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let saved = sidebar.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    draw(cx);
    assert!(!sidebar.read_with(cx, |s, _| s.is_open_for_test(&saved)));
    let row = cx.debug_bounds("agent-sidebar-row-0").expect("the saved chat's row");
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(sidebar.read_with(cx, |s, _| s.is_open_for_test(&saved)));
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows, vec![(None, "Weekly report".into(), false)], "{rows:?}");
    assert_eq!(unsent(&view, cx), 0);
    let tabs_left = view.read_with(cx, |s, cx| s.agent.bench.read(cx).global_tabs(cx));
    assert_eq!(tabs_left.len(), 1, "{tabs_left:?}");
}

/// A new chat stays off the list until it starts; then it is listed first,
/// above chats saved while it waited.
#[gpui::test]
fn a_new_chat_is_listed_once_it_starts(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    assert_eq!(sidebar.read_with(cx, |s, _| s.rows_for_test()), vec![]);
    assert_eq!(sidebar.read_with(cx, |s, _| s.unsent_for_test()), 1);

    // A chat saved meanwhile is listed; the new chat still is not.
    sidebar.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
    });
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows,
        vec![(None, "Weekly report".into(), false)],
        "{rows:?}"
    );

    // The new chat starts (its Agent in a terminal): it is listed, first.
    let tab = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)[0].clone()
    });
    assert!(tab.launcher, "{tab:?}");
    view.update_in(cx, |s, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, true, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        let wb = s.agent.bench.clone();
        wb.update(cx, |wb, cx| {
            wb.place(tab.group.unwrap(), Some(tab.tab), std::rc::Rc::new(item), cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(!rows[0].2 && rows[0].1 != "Weekly report", "{rows:?}");
    assert_eq!(rows[1].1, "Weekly report", "{rows:?}");
    assert_eq!(sidebar.read_with(cx, |s, _| s.unsent_for_test()), 0);
}

#[gpui::test]
fn chats_file_into_spaces_come_out_and_archive_by_choice(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);

    // New chat twice: the one not sent yet is shown again, not doubled, and
    // neither is listed.
    command(&view, cx, Command::NewThread);
    command(&view, cx, Command::NewThread);
    cx.run_until_parked();
    let (listed, unsent) = view.read_with(cx, |s, cx| {
        let sidebar = s.agent.sessions.read(cx);
        (sidebar.rows_for_test().len(), sidebar.unsent_for_test())
    });
    assert_eq!((listed, unsent), (0, 1));

    // Two saved chats that sleep; one goes into a Space and comes back out.
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let (work, report) = sidebar.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        let report = s.add_saved_session_for_test("Fix login", Some(PathBuf::from("/tmp")));
        cx.notify();
        (work, report)
    });
    sidebar.update(cx, |s, cx| s.move_for_test(&report, Some(work.clone()), cx));
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows[0],
        (Some("Work".into()), "Fix login".into(), false),
        "{rows:?}"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-heading-chats").is_some(),
        "with a Space, the loose chats have their heading"
    );
    sidebar.update(cx, |s, cx| s.move_for_test(&report, None, cx));
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert!(rows.iter().all(|(space, _, _)| space.is_none()), "{rows:?}");

    // Deleting a sleeping chat removes it directly (no Archived drawer).
    sidebar.update(cx, |s, cx| s.remove_for_test(&report, cx));
    draw(cx);
    assert!(
        sidebar
            .read_with(cx, |s, _| s.card_for_test("Fix login"))
            .is_none()
    );
    assert!(cx.debug_bounds("agent-sidebar-archived").is_none());

    // Deleting a Space removes its chats along with it.
    let weekly = sidebar
        .read_with(cx, |s, _| s.card_for_test("Weekly report"))
        .unwrap();
    sidebar.update(cx, |s, cx| {
        s.move_for_test(&weekly, Some(work.clone()), cx);
        s.remove_space_for_test(&work, cx);
    });
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert!(
        rows.iter().all(|(_, title, _)| title != "Weekly report"),
        "{rows:?}"
    );
    assert!(cx.debug_bounds("agent-sidebar-archived").is_none());
}

/// Simulate a new application launch on the same saved preferences.
fn enter_ade_startup(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    view.update(cx, |s, cx| {
        s.intro = ade_intro::Intro::for_launch(true);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
}

// Exercise both routes on every CI host. Headless WebHost accepts web content
// even when the shipping backend is unavailable, so choose capabilities first.
fn play_intro_as(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    os: crate::platform::os::Os,
    preview: bool,
) {
    let caps = crate::platform::capabilities::Capabilities::for_os(os);
    view.update_in(cx, |s, w, cx| {
        s.intro.play_with(preview, &caps, w, cx);
        s.frame.focus.focus(w, cx);
    });
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn ade_intro_linux_has_native_navigation_login_retry_and_local_completion(cx: &mut TestAppContext) {
    use crate::{features::cloud::account, platform::os::Os};
    use po_client::cloud_access::account::{Error, Status, sign_in_fixture};
    let (view, cx) = setup_agent_view(cx);
    let (broker, browser, control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.), "{id}");
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    play_intro_as(&view, cx, Os::Linux, false);
    assert!(cx.debug_bounds("native-intro").is_some());
    assert!(cx.debug_bounds("intro-agents").is_some());
    assert!(cx.debug_bounds("launcher-composer-input").is_none());
    click(cx, "intro-next");
    assert!(cx.debug_bounds("intro-sign-in").is_some(), "after next");
    click(cx, "intro-back");
    assert!(cx.debug_bounds("intro-agents").is_some(), "after back");
    cx.simulate_keystrokes("right");
    draw(cx);
    assert!(cx.debug_bounds("intro-sign-in").is_some(), "after right arrow");
    assert!(cx.debug_bounds("intro-sign-in-error").is_none());
    click(cx, "intro-sign-in");
    settle_cloud(&view, cx, "sign in", &|_, _| control.starts() == 1);
    control.fail(Error::SecureStorageLocked);
    settle_cloud(&view, cx, "keyring locked", &|_, cx| {
        account::snapshot(cx).is_some_and(|s| s.error == Some(Error::SecureStorageLocked))
    });
    draw(cx);
    assert!(cx.debug_bounds("intro-sign-in-error").is_some());
    control.hold();
    click(cx, "intro-sign-in");
    settle_cloud(&view, cx, "retry", &|_, _| control.starts() == 2);
    control.fail(Error::SecureStorage);
    settle_cloud(&view, cx, "service unavailable", &|_, cx| {
        account::snapshot(cx).is_some_and(|s| s.error == Some(Error::SecureStorage))
    });
    cx.simulate_resize(size(px(640.), px(540.)));
    draw(cx);
    click(cx, "intro-next");
    assert!(cx.debug_bounds("intro-skip").is_none());
    click(cx, "intro-next");
    assert!(cx.debug_bounds("ade-intro").is_none());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    assert!(view.read_with(cx, |s, cx| s.prefs.store.read(cx).state.ade_onboarding_completed));
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("ade-intro").is_none());
}

#[gpui::test]
fn ade_intro_failure_replaces_the_web_scene_and_ignores_stale_completion(cx: &mut TestAppContext) {
    use crate::platform::os::Os;
    let (view, cx) = setup_agent_view(cx);
    play_intro_as(&view, cx, Os::Macos, true);
    view.update_in(cx, |s, w, cx| {
        let ade_intro::Intro::Playing { board, .. } = &s.intro else { panic!("web scene") };
        let id = board.entity_id();
        s.intro_message(id, r#"{"action":"failed"}"#, w, cx);
        s.intro_message(id, r#"{"action":"finish"}"#, w, cx);
        assert!(s.intro.previewing());
    });
    draw(cx);
    assert!(cx.debug_bounds("native-intro").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("ade-intro").is_none());
    assert!(!view.read_with(cx, |s, cx| s.prefs.store.read(cx).state.ade_onboarding_completed));
}

#[gpui::test]
fn ade_intro_owns_the_window_until_the_final_camera_move(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    play_intro_as(&view, cx, crate::platform::os::Os::Macos, false);
    let first = view.read_with(cx, |s, _| {
        let ade_intro::Intro::Playing { board, .. } = &s.intro else { panic!("first scene") };
        board.entity_id()
    });
    cx.simulate_keystrokes("enter escape");
    draw(cx);
    assert!(cx.debug_bounds("ade-intro").is_some());
    for (w, h) in [(1440., 900.), (1080., 700.), (1280., 800.)] {
        cx.simulate_resize(size(px(w), px(h)));
        draw(cx);
        let board = cx.debug_bounds("ade-onboarding-board").expect("first scene");
        assert_eq!(board.size, size(px(w), px(h)));
        for hidden in ["launcher-page", "launcher-stage", "launcher-composer-input",
                       "agent-sidebar-grid-machine-local"] {
            assert!(cx.debug_bounds(hidden).is_none(), "{hidden}");
        }
    }
    // Headless GPUI does not execute WebKit. Exercise the same completion
    // message the scene sends when its camera reaches the workspace.
    view.update_in(cx, |s, w, cx| {
        s.intro_message(first, r#"{"action":"status"}"#, w, cx);
        s.intro_message(first, r#"{"action":"finish"}"#, w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-intro").is_none());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    assert!(view.read_with(cx, |s, cx| s.prefs.store.read(cx).state.ade_onboarding_completed));
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("ade-intro").is_none());
    let input = cx.debug_bounds("launcher-composer-input").unwrap();
    cx.simulate_click(input.center(), Modifiers::none());
    cx.simulate_keystrokes("alt-shift-l");
    draw(cx);
    assert!(cx.debug_bounds("ade-onboarding-board").is_some());
    assert!(cx.debug_bounds("launcher-page").is_none());
    view.update_in(cx, |s, w, cx| {
        s.intro_message(first, r#"{"action":"finish"}"#, w, cx);
        assert!(s.intro.previewing(), "stale completion must not close a replay");
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("ade-onboarding-board").is_none());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
}

#[gpui::test]
fn ade_intro_login_failure_retry_and_replay_share_the_account_broker(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use po_client::cloud_access::account::{Status, sign_in_fixture};
    let (view, cx) = setup_agent_view(cx);
    let (broker, browser, control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    play_intro_as(&view, cx, crate::platform::os::Os::Macos, false);
    let send = |body: &str, cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| {
            let ade_intro::Intro::Playing { board, .. } = &s.intro else {
                panic!("intro must remain open")
            };
            s.intro_message(board.entity_id(), body, w, cx);
        });
    };
    send(r#"{"action":"signIn"}"#, cx);
    settle_cloud(&view, cx, "sign in", &|_, cx| {
        account::signing_in(cx) && control.starts() == 1
    });
    send(r#"{"action":"signIn"}"#, cx);
    assert_eq!(control.starts(), 1);
    control.fail(po_client::cloud_access::account::Error::Unavailable);
    settle_cloud(&view, cx, "login failed", &|_, cx| {
        account::snapshot(cx).is_some_and(|s| s.status == Status::SignedOut && s.error.is_some())
    });
    send(r#"{"action":"status"}"#, cx);
    // A replay is interactive too. It only suppresses writing the first-run preference.
    play_intro_as(&view, cx, crate::platform::os::Os::Macos, true);
    draw(cx);
    control.hold();
    send(r#"{"action":"signIn"}"#, cx);
    settle_cloud(&view, cx, "retry via shared login", &|_, cx| {
        account::signing_in(cx) && control.starts() == 2
    });
    control.complete("alice");
    settle_cloud(&view, cx, "account accepted", &|_, cx| {
        account::has_account(cx)
    });
    send(r#"{"action":"status"}"#, cx);
    send(r#"{"action":"finish"}"#, cx);
    assert!(!view.read_with(cx, |s, cx| {
        s.prefs.store.read(cx).state.ade_onboarding_completed
    }));
}

#[gpui::test]
fn ade_intro_opens_shared_browser_auth_without_forcing_a_mode(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use po_client::cloud_access::account::{Status, account_fixture};
    let (view, cx) = setup_agent_view(cx);
    let (broker, browser) = account_fixture();
    cx.update(|_, cx| account::install_fixture(broker.clone(), browser, cx));
    cx.update(|_, cx| account::sign_out(cx));
    play_intro_as(&view, cx, crate::platform::os::Os::Macos, false);
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    view.update_in(cx, |s, w, cx| {
        let ade_intro::Intro::Playing { board, .. } = &s.intro else {
            panic!("missing intro")
        };
        s.intro_message(board.entity_id(), r#"{"action":"signIn"}"#, w, cx);
    });
    settle_cloud(&view, cx, "browser handoff", &|_, cx| {
        account::snapshot(cx).is_some_and(|s| s.can_reopen)
    });
    cx.run_until_parked();
    let url = url::Url::parse(&cx.opened_url().expect("desktop launched browser")).unwrap();
    assert_eq!(url.path(), "/login");
    assert!(!url.query_pairs().any(|(key, _)| key == "mode"));
    assert!(
        url.query_pairs()
            .any(|(k, v)| k == "desktop_callback" && v.starts_with("http://127.0.0.1:"))
    );
    broker.cancel();
}

#[gpui::test]
fn ade_intro_create_checks_workspace_and_submits_only_once(cx: &mut TestAppContext) {
    use crate::features::cloud::{account, creation_organization};
    use po_client::cloud_access::account::{Error, responding_account_fixture};
    use std::sync::{Arc, Mutex};

    let posts = Arc::new(Mutex::new(Vec::new()));
    let requests = posts.clone();
    let (broker, browser) = responding_account_fixture(Arc::new(move |req| {
        let path = req.path.trim_end_matches('/');
        if path.ends_with("/organizations") {
            return Ok(serde_json::json!({"code":0, "data":[{
                "id":"org-intro", "name":"Team", "can_create_projects":true,
                "can_manage_space":true, "is_default":true
            }]}));
        }
        if req.method == "POST" && path.ends_with("/projects") {
            requests
                .lock()
                .unwrap()
                .push(req.body.clone().unwrap_or_default());
            return Err(Error::Response(403, None, Default::default()));
        }
        Ok(serde_json::json!({"code":0,"data":[]}))
    }));
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    play_intro_as(&view, cx, crate::platform::os::Os::Macos, false);
    let id = view.update_in(cx, |s, w, cx| {
        let ade_intro::Intro::Playing { board, .. } = &s.intro else {
            panic!("missing intro")
        };
        let id = board.entity_id();
        s.intro_message(id, r#"{"action":"prepareCloud"}"#, w, cx);
        id
    });
    settle_cloud(&view, cx, "creation workspace", &|_, cx| {
        creation_organization(cx).is_some_and(|org| org.id == "org-intro")
    });
    let send = |workspace: &str, cx: &mut VisualTestContext| {
        let body = serde_json::json!({"action":"create", "draft":{
            "workspace":workspace,"name":"From intro","color":"5c8a8a",
            "shape":"imacg3","emails":[]
        }})
        .to_string();
        view.update_in(cx, |s, w, cx| s.intro_message(id, &body, w, cx));
    };
    send("stale-org", cx);
    assert!(view.read_with(cx, |s, _| s.intro.active()));
    send("org-intro", cx);
    send("org-intro", cx);
    settle_cloud(&view, cx, "native create request", &|_, _| {
        !posts.lock().unwrap().is_empty()
    });
    view.read_with(cx, |s, cx| {
        assert!(!s.intro.active());
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
    });
    let posts = posts.lock().unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["name"], "From intro");
    assert_eq!(posts[0]["org_id"], "org-intro");
}

#[gpui::test]
fn ade_intro_skips_secondary_windows_and_ide(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    assert!(!ade_intro::Intro::for_launch(false).active());
    command(&view, cx, Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Files));
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("ade-intro").is_none());
}

#[gpui::test]
fn ade_intro_replays_immediately_from_appearance_without_changing_startup(cx: &mut TestAppContext) {
    use super::appearance_settings::click_appearance;
    use crate::features::settings::{Page, Preferences};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(960.)));
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.add_saved_session_for_test("Existing chat", None);
            cx.notify();
        });
        s.agent.launcher.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    draw(cx);
    let mut legacy = view.read_with(cx, |s, cx| {
        serde_json::to_value(&s.prefs.store.read(cx).state).unwrap()
    });
    legacy["experimental"]["always_onboarding"] = true.into();
    legacy["ade_onboarding_completed"] = true.into();
    let restored = Preferences::from_stored(legacy).unwrap();
    assert!(
        serde_json::to_value(&restored).unwrap()["experimental"]
            .get("always_onboarding")
            .is_none()
    );
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| p.change(|p| *p = restored, cx));
    });
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("ade-onboarding-board").is_none());

    for completed in [true, false] {
        view.update_in(cx, |s, w, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(|p| p.ade_onboarding_completed = completed, cx);
            });
            s.open_settings(Page::Appearance, w, cx);
        });
        cx.run_until_parked();
        draw(cx);
        let visible = cx.update(|w, _| {
            gpui_kit::base::test_support::snapshots(w)
                .into_iter()
                .any(|s| s.path().contains(&ElementId::from("replay-onboarding")))
        });
        if completed {
            assert!(!visible);
        }
        if !visible {
            click_appearance(cx, "advanced-style-tools");
        }
        click_appearance(cx, "replay-onboarding");
        assert!(cx.debug_bounds("ade-onboarding-board").is_some());
        view.read_with(cx, |s, cx| {
            assert!(!s.modal(cx));
            assert!(s.intro.previewing());
        });
        if completed {
            cx.simulate_keystrokes("escape");
        } else {
            view.update_in(cx, |s, w, cx| s.finish_intro(w, cx));
        }
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("launcher-composer-input").is_some());
        view.read_with(cx, |s, cx| {
            let prefs = &s.prefs.store.read(cx).state;
            assert_eq!(prefs.ade_onboarding_completed, completed);
            assert!(!prefs.experimental.always_show_onboarding_coachmarks);
        });
        enter_ade_startup(&view, cx);
        assert_eq!(cx.debug_bounds("ade-onboarding-board").is_some(), !completed);
    }
}

/// Resizing the Shell window must update the main-canvas launcher composer
/// width and centering on the exact same draw frame (zero lag / zero drift).
#[gpui::test]
fn main_canvas_launcher_composer_tracks_window_resize_in_one_frame(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# Puppy Two\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    for window_w in [1280f32, 900., 780., 1040., 720., 1360.] {
        cx.update(|w, cx| {
            w.resize(size(px(window_w), px(800.)));
            w.bounds_changed(cx);
            w.draw(cx).clear(cx);
        });
        let editor = view.read_with(cx, |s, _| s.frame.layout.editor);
        let stage = cx
            .debug_bounds("launcher-stage")
            .expect("launcher stage painted");
        let expected_w =
            (editor.w - 48.).clamp(0., crate::app::agent_bench::HERO_COLUMN_MAX);
        assert!(
            (f32::from(stage.size.width) - expected_w).abs() < 1.0,
            "at window width {window_w} (editor.w = {}), launcher stage width {} drifted from {expected_w}",
            editor.w,
            f32::from(stage.size.width),
        );
        let stage_center = f32::from(stage.center().x);
        let editor_center = editor.x + editor.w * 0.5;
        assert!(
            (stage_center - editor_center).abs() < 1.0,
            "at window width {window_w}, launcher stage center {stage_center} drifted from editor center {editor_center}",
        );
    }
}

#[gpui::test]
fn right_sidebar_toggle_button_expands_and_collapses_from_same_top_right_spot(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.left_sidebar_layout = Default::default(), cx)
        })
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    std::fs::write(root.join("notes.md"), "# Hello\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(root.clone()))
        });
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "opened folder", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
    });
    draw(cx);

    let right_open =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.panes.read(cx).right().open);
    let header = px(crate::theme::HEADER);
    let has_captions =
        cx.update(|window, _| crate::app::chrome::window_frame::window_controls::should_show(window));
    let captions = cx
        .debug_bounds("window-control-minimize")
        .or_else(|| cx.debug_bounds("window-control-maximize"))
        .or_else(|| cx.debug_bounds("window-control-close"));
    assert_eq!(captions.is_some(), has_captions);
    let content_end = px(1280. - crate::theme::metric::TITLEBAR_CONTENT_END);
    let expected_right = captions
        .map(|controls| controls.origin.x - px(crate::theme::metric::TITLEBAR_CAPTION_ACTIONS_GAP))
        .unwrap_or(content_end);

    // Default headerless mode: right sidebar starts closed, with the active
    // computer's logo trigger pinned flush with the trailing titlebar inset.
    assert!(!right_open(cx));
    assert!(
        cx.debug_bounds("toggle-right-sidebar-local").is_some(),
        "local workspace uses the local computer emblem on the top-right toggle"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar-mark").is_some()
            && cx.debug_bounds("toggle-right-sidebar-expand-icon").is_none(),
        "collapsed top-right trigger renders the computer logo mark at rest"
    );
    let closed_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("closed right sidebar shows top-right expand toggle");
    assert!(
        closed_toggle.bottom() <= header,
        "toggle sits inside the top 40px bar: {closed_toggle:?}"
    );
    assert!(
        (closed_toggle.right() - expected_right).abs() <= px(1.0),
        "toggle hugs the right edge: got {:?}, expected {expected_right:?}",
        closed_toggle.right()
    );

    // Hovering the collapsed computer logo morphs it into `«` (chevrons-left)
    // to suggest expanding, and moving away restores the computer logo.
    cx.simulate_mouse_move(closed_toggle.center(), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar-expand-icon").is_some()
            && cx.debug_bounds("toggle-right-sidebar-mark").is_none(),
        "hovering the collapsed top-right computer logo morphs it into the double-left expand chevrons"
    );
    cx.simulate_mouse_move(point(px(640.), px(200.)), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar-mark").is_some()
            && cx.debug_bounds("toggle-right-sidebar-expand-icon").is_none(),
        "unhovering the collapsed top-right trigger restores the computer logo"
    );

    // Clicking near the right edge of the button must expand the right sidebar
    // rather than being intercepted by the collapsed edge resize lane.
    let near_right_edge = point(closed_toggle.right() - px(2.), closed_toggle.center().y);
    cx.simulate_click(near_right_edge, Modifiers::none());
    draw(cx);
    assert!(right_open(cx), "clicking toggle-right-sidebar expands right sidebar");
    assert!(cx.debug_bounds("inspector-drawer-header").is_some());

    // Row 1 always keeps a separate device switch and collapse button.
    let open_header = cx
        .debug_bounds("inspector-drawer-header")
        .expect("open right sidebar renders inspector header");
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_none(),
        "open right sidebar hides the external toggle outside the right drawer"
    );
    let computer_chip = cx
        .debug_bounds("inspector-computer-identity")
        .expect("open right sidebar renders computer identity chip");
    assert!(
        computer_chip.origin.x >= open_header.origin.x
            && computer_chip.right() <= open_header.right(),
        "computer collapse chip lives inside the right drawer header: chip={computer_chip:?}, header={open_header:?}"
    );
    // PaneChrome::end_pane reserves a separate caption strip on Windows
    // and Linux CSD. Its buttons must never cover the drawer's controls.
    let drawer_top = if has_captions {
        let close = cx.debug_bounds("window-control-close").unwrap();
        assert_eq!(close.bottom(), header);
        assert!((computer_chip.right() - content_end).abs() <= px(1.));
        header
    } else {
        assert!(
            (computer_chip.center().x - closed_toggle.center().x).abs() <= px(1.),
            "the computer must stay at the same position across the toggle: {closed_toggle:?} / {computer_chip:?}"
        );
        px(0.)
    };
    assert_eq!(open_header.top(), drawer_top);
    cx.simulate_mouse_move(point(px(640.), px(200.)), None, Modifiers::none());
    draw(cx);
    let computer_mark = cx.debug_bounds("inspector-device-computer-mark").unwrap();
    let device = cx.debug_bounds("inspector-device-computer").unwrap();
    assert!(device.contains(&computer_mark.center()));
    assert!(
        cx.debug_bounds("inspector-computer-collapse-icon")
            .is_some()
    );
    let resources = cx.debug_bounds("inspector-resource-row").unwrap();
    let files_tab_bounds = cx
        .debug_bounds("inspector-tab-files")
        .expect("Files tab renders inside open inspector header");
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    let more_btn_bounds = cx
        .debug_bounds("inspector-computer-more")
        .expect("Overflow menu button renders inside open inspector header");
    let compact = px(crate::theme::control_compact());
    let left_row = px(crate::theme::control());
    assert!(
        compact < left_row,
        "right inspector header controls stay one size smaller than left sidebar rows"
    );
    for (name, bounds) in [
        ("toggle-right-sidebar", closed_toggle),
        ("inspector-computer-identity", computer_chip),
        ("inspector-tab-files", files_tab_bounds),
        ("inspector-computer-more", more_btn_bounds),
    ] {
        assert!(
            (bounds.size.height - compact).abs() <= px(0.5),
            "{name} height must match compact inspector bar height {compact:?}: got {:?}",
            bounds.size.height
        );
    }

    // Both sides align within their respective first content rows.
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
    for control in [closed_toggle, add] {
        assert!((local.center().y - control.center().y).abs() <= px(0.5));
    }
    for control in [device, computer_chip, more_btn_bounds] {
        assert!((local.center().y + drawer_top - control.center().y).abs() <= px(0.5));
    }
    assert!(open_header.bottom() <= resources.top());
    assert!(resources.contains(&files_tab_bounds.center()));

    // The device identity stays visible while hovering the collapse button.
    for control in [computer_chip, files_tab_bounds] {
        cx.simulate_mouse_move(control.center(), None, Modifiers::none());
        draw(cx);
        assert_eq!(
            cx.debug_bounds("inspector-device-computer-mark"),
            Some(computer_mark)
        );
        assert!(
            cx.debug_bounds("inspector-computer-collapse-icon")
                .is_some()
        );
    }

    // Hovering and clicking the computer chip collapses the right sidebar and
    // restores the collapsed computer-logo trigger.
    cx.simulate_mouse_move(computer_chip.center(), None, Modifiers::none());
    draw(cx);
    cx.simulate_click(computer_chip.center(), Modifiers::none());
    draw(cx);
    assert!(
        !right_open(cx),
        "clicking inspector-computer-identity collapses right sidebar"
    );
    assert!(cx.debug_bounds("inspector-drawer-header").is_none());
    assert_eq!(cx.debug_bounds("toggle-right-sidebar"), Some(closed_toggle));
    if has_captions {
        // The pointer remains below the caption strip after clicking the chip.
        assert!(cx.debug_bounds("toggle-right-sidebar-mark").is_some());
        assert!(cx.debug_bounds("toggle-right-sidebar-expand-icon").is_none());
        cx.simulate_mouse_move(closed_toggle.center(), None, Modifiers::none());
        draw(cx);
    }
    assert!(
        cx.debug_bounds("toggle-right-sidebar-expand-icon")
            .is_some(),
        "the button under the pointer immediately offers to reopen the drawer"
    );
    cx.simulate_mouse_move(point(px(640.), px(200.)), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_some()
            && cx.debug_bounds("toggle-right-sidebar-mark").is_some(),
        "collapsing restores the top-right computer logo trigger"
    );

    // Normal Header mode (`hidden_header == false`): collapsed shows the
    // computer logo trigger in the Header; once open, the Header hides it and
    // collapsing happens via the drawer's computer identity chip.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.experimental.hidden_header = false, cx)
        });
    });
    draw(cx);
    let header_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("normal Header mode renders top-right computer logo trigger while collapsed");
    assert!(header_toggle.bottom() <= header);
    let grid_tile = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    assert!(grid_tile.top() >= header);
    assert_eq!(grid_tile.size, size(px(32.), px(32.)));
    assert!((header_toggle.right() - expected_right).abs() <= px(1.0));

    cx.simulate_click(header_toggle.center(), Modifiers::none());
    draw(cx);
    assert!(right_open(cx));
    let drawer_header = cx
        .debug_bounds("inspector-drawer-header")
        .expect("inspector header painted below Header");
    assert!(
        drawer_header.origin.y >= header,
        "inspector header sits below the full-width Header: {drawer_header:?}"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_none(),
        "Header hides the external toggle while the right drawer is open"
    );
    assert!(
        cx.debug_bounds("inspector-device-computer-mark").is_some()
            && cx
                .debug_bounds("inspector-computer-collapse-icon")
                .is_some(),
        "the device and the collapse button both return on reopening"
    );

    let header_mode_chip = cx
        .debug_bounds("inspector-computer-identity")
        .expect("drawer computer chip present in normal Header mode");
    cx.simulate_click(header_mode_chip.center(), Modifiers::none());
    draw(cx);
    assert!(!right_open(cx));

    // Motion-enabled (`reduce_motion == false`) transition hygiene:
    // 1. Expanding from collapsed hides `toggle-right-sidebar` on Frame 0 while
    //    `PanePhase::Opening` starts (zero 1-frame logo flash).
    // 2. Collapsing by clicking the computer chip locks `»` for the entire
    //    `PanePhase::Closing` slide-out even after moving the pointer away,
    //    and keeps `toggle-right-sidebar` hidden until `PanePhase::Closed`.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.experimental.hidden_header = true, cx)
        });
    });
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw(cx);
    let animated_toggle = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("collapsed trigger ready for animated expand");
    cx.simulate_mouse_move(animated_toggle.center(), None, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("toggle-right-sidebar-expand-icon").is_some());
    cx.simulate_click(animated_toggle.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.panes.read(cx).right_phase().is_committed_open(),
            "clicking collapsed trigger immediately enters Opening/Open"
        );
    });
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_none(),
        "collapsed trigger disappears on Frame 0 of Opening with zero logo flash"
    );

    // Settle open, then trigger an animated collapse from the computer chip.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw(cx);
    let animated_chip = cx
        .debug_bounds("inspector-computer-identity")
        .expect("open computer chip ready for animated collapse");
    cx.simulate_mouse_move(animated_chip.center(), None, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-computer-collapse-icon").is_some());
    cx.simulate_click(animated_chip.center(), Modifiers::none());
    // Immediately move pointer away while the drawer is mid-`Closing` slide-out.
    cx.simulate_mouse_move(point(px(200.), px(200.)), None, Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.panes.read(cx).right_phase().is_closing(),
            "Frame 0 of animated collapse stays in PanePhase::Closing"
        );
    });
    assert!(
        cx.debug_bounds("inspector-computer-collapse-icon").is_some()
            && cx.debug_bounds("inspector-computer-mark").is_none(),
        "collapsing via computer chip keeps `»` locked during Closing without flashing back to the computer logo"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_none(),
        "collapsed top-right trigger waits until Closing settles to Closed"
    );
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_some()
            && cx.debug_bounds("toggle-right-sidebar-mark").is_some(),
        "settling to Closed cleanly restores the collapsed computer logo trigger"
    );

    // A fresh ADE View window starts on Files even when preferences store
    // Changes from IDE View.
    view.update_in(cx, |s, w, cx| {
        let preferences = s.prefs.store.clone();
        preferences.update(cx, |store, cx| {
            store.change(
                |p| {
                    p.workspace_view = crate::features::settings::WorkspaceView::Agent;
                    p.right_sidebar_surface =
                        crate::features::settings::RightSidebarSurface::Changes;
                },
                cx,
            )
        });
        let panes = cx.new(|cx| crate::app::panes::PaneLayout::new(false, w, cx));
        let context = crate::app::context::ContextTools::new(w, cx);
        let handles = context.handles(
            s.explorer.view.clone(),
            s.editor.clone(),
            s.session.docs.clone(),
            s.cloud.read(cx).screen.clone(),
        );
        let sidebar = cx.new(|cx| {
            crate::app::right_sidebar::RightSidebar::new(
                Surface::Agent,
                preferences,
                panes,
                s.agent.bench.clone(),
                handles,
                cx,
            )
        });
        sidebar.read_with(cx, |sb, _| {
            assert!(
                sb.is(Surface::Files),
                "fresh ADE View right sidebar defaults to Files despite stored Changes preference"
            );
        });
    });

    // Reopening after Changes uses the primary computer surface.
    command(&view, cx, Command::Changes);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Git, cx));
    });
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert!(!right_open(cx));
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            s.right_shows(Surface::Files, cx),
            "reopening This Mac defaults to Files, not Changes or Screen"
        );
    });
}

#[gpui::test]
fn right_sidebar_header_ground_matches_active_surface_and_skips_double_inset(
    cx: &mut TestAppContext,
) {
    use crate::ui::appearance::ActiveAppearance as _;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("guide.md");
    std::fs::write(&note, "# Guide\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    // The folder is read on worker threads: Changes (below) does nothing
    // until it is open.
    settle_cloud(&view, cx, "workspace opened", &|s, cx| {
        s.files(cx).workspace.is_some()
    });
    draw(cx);

    // Embedded Preview editor sits under inspector-drawer-header, so it must
    // not stack an extra floating-header chrome inset on top of it.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.editor.read(cx).chrome_inset(cx), 0.);
    });

    // Files and the embedded tree match the left sidebar.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Files, cx));
        assert_eq!(t.auxiliary(), t.sidebar);
        assert_ne!(t.sidebar, t.canvas);
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.sidebar);
        assert_eq!(s.explorer.view.read(cx).painted_ground(cx), t.sidebar);
    });

    // Both sidebars use the same hairline against their shared background.
    let left_divider = cx
        .debug_bounds("left-sash-divider")
        .expect("left sidebar divider");
    let right_divider = cx
        .debug_bounds("right-sash-divider")
        .expect("right sidebar divider");
    assert_eq!(
        f32::from(left_divider.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
    assert_eq!(right_divider.size.width, left_divider.size.width);

    // Preview keeps the sidebar ground around the document.
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(note.clone()), w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Preview, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.sidebar);
    });

    // Changes shares the same drawer material.
    command(&view, cx, Command::Changes);
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert!(s.right_shows(Surface::Git, cx));
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.sidebar);
    });

    // Switching back to IDE View restores the shaded right auxiliary sidebar
    // ground and its 0.5px hairline border.
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Files),
    );
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let t = cx.palette();
        assert_eq!(t.auxiliary(), t.sidebar);
        assert_eq!(s.sidebar.read(cx).surface_bg(cx), t.sidebar);
        assert_eq!(s.explorer.view.read(cx).painted_ground(cx), t.sidebar);
    });
    let ide_left = cx
        .debug_bounds("left-sash-divider")
        .expect("IDE left sidebar divider");
    let ide_right = cx
        .debug_bounds("right-sash-divider")
        .expect("IDE right sidebar divider");
    assert_eq!(
        f32::from(ide_left.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
    assert_eq!(
        f32::from(ide_right.size.width),
        crate::theme::metric::SHELL_DIVIDER_WIDTH
    );
}

/// Cards team up: one dropped on a pane's edge brings its chat in there,
/// panes rearrange on any edge (beside or above and below one another), and
/// a pane closed gets a card of its own again (its chat keeps running,
/// unseen).
/// A computer is the list's outer group, matching a chat card's height, above
/// its cards, and clicking its chevron folds them away and brings them back.
#[gpui::test]
fn a_computer_is_a_heading_over_its_cards(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sidebar.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac's heading");
    let card = cx.debug_bounds("agent-sidebar-row-0").expect("the card");
    assert!(
        heading.bottom() <= card.top(),
        "the computer heads its cards"
    );
    assert!(
        (heading.size.height - card.size.height).abs() < px(1.),
        "machine element height matches chat row height: {heading:?} vs {card:?}"
    );

    let chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("This Mac's disclosure chevron");
    cx.simulate_click(chevron.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "folded, its cards go"
    );
    let chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .unwrap();
    cx.simulate_click(chevron.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
}

/// A Space folds to its heading, which then counts its cards; the fold is
/// the user's arrangement and is kept with it.
#[gpui::test]
fn a_space_folds_to_its_heading(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let work = sessions.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        work
    });
    for title in ["Weekly report", "Fix login"] {
        let card = sessions
            .read_with(cx, |s, _| s.card_for_test(title))
            .unwrap();
        sessions.update(cx, |s, cx| s.move_for_test(&card, Some(work.clone()), cx));
    }
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());

    let heading = Box::leak(format!("agent-sidebar-heading-{work}").into_boxed_str());
    let at = cx.debug_bounds(heading).expect("the Space's heading");
    cx.simulate_click(at.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "folded, its cards go"
    );
    assert!(sessions.read_with(cx, |s, _| s.library().space(&work).unwrap().folded));

    let at = cx.debug_bounds(heading).unwrap();
    cx.simulate_click(at.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());
    assert!(!sessions.read_with(cx, |s, _| s.library().space(&work).unwrap().folded));
}

/// ⌘K puts the keys in the sidebar's search: the list keeps the cards it
/// finds, says so when it finds none, Enter shows the first one found and
/// Escape brings the whole list back.
#[gpui::test]
fn the_search_keeps_the_cards_it_finds(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "sidebar keeps no resting search bar until ⌘K is pressed"
    );

    command(&view, cx, Command::SearchSessions);
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-search").is_some());
    cx.simulate_input("LOGIN");
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-row-1").is_none(),
        "only the card found stays"
    );

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let fix = sessions.read_with(cx, |s, _| s.card_for_test("Fix login"));
    assert_eq!(sessions.read_with(cx, |s, _| s.shown_for_test()), fix);

    // The card took the keys; ⌘K gives them back to the search.
    command(&view, cx, Command::SearchSessions);
    cx.simulate_input("zzz");
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-no-matches").is_some());
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_none());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-1").is_some(),
        "the whole list again"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "Escape dismisses the sidebar search bar"
    );
}

/// Scrolled past, a computer's heading stays at the top of the list while
/// its cards still show.
#[gpui::test]
fn a_scrolled_computers_heading_stays_on_top(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(420.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        for n in 0..24 {
            s.add_saved_session_for_test(&format!("Chat {n}"), None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-pinned").is_none());
    let first = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: first.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
        ..Default::default()
    });
    draw(cx);
    draw(cx);
    let pinned = cx
        .debug_bounds("agent-sidebar-pinned")
        .expect("This Mac's heading stays on top");
    // The list sits under the New chat row; the heading pins to the list's top.
    let list = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    assert!(
        (pinned.top() - list.top()).abs() < px(8.),
        "pinned at the top of the sidebar list: {pinned:?} vs {list:?}"
    );
}

#[gpui::test]
fn cards_team_up_rearrange_and_take_out(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{Axis, Edge, PaneTree, AgentBenchEvent};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let (fix, weekly) = sidebar.update(cx, |s, cx| {
        let weekly = s.add_saved_session_for_test("Weekly report", None);
        let fix = s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        (fix, weekly)
    });
    sidebar.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(sidebar.read_with(cx, |s, _| s.shown_for_test()), Some(fix.clone()));
    let fix_tab = sidebar.read_with(cx, |s, _| s.tabs_for_test(&fix))[0];

    // Weekly report's card dropped on the right edge of Fix login's pane.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: weekly.clone(),
            target: fix_tab,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![(None, vec!["Fix login".to_owned(), "Weekly report".to_owned()])],
        "{cards:?}"
    );
    let tabs = sidebar.read_with(cx, |s, _| s.tabs_for_test(&fix));
    assert_eq!(tabs.len(), 2);
    let shown = |cx: &mut VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.global_tabs(cx)
                .into_iter()
                .filter(|t| t.group.is_some())
                .map(|t| t.tab)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(shown(cx).len(), 2, "both chats show side by side");

    // Weekly report's pane moves to the left of Fix login's.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::PaneDropped {
            tab: tabs[1],
            target: tabs[0],
            edge: Edge::Left,
        })
    });
    cx.run_until_parked();
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(cards[0].1, ["Weekly report", "Fix login"], "{cards:?}");

    // Fix login's pane goes under Weekly report's: one above the other.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::PaneDropped {
            tab: tabs[0],
            target: tabs[1],
            edge: Edge::Bottom,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Vertical,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(tabs[1])),
            second: Box::new(PaneTree::Pane(tabs[0])),
        })),
        "{panes:?}"
    );
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(cards[0].1, ["Weekly report", "Fix login"], "{cards:?}");

    // Closed, Weekly report is a card of its own right after the one it
    // left, which shows Fix login alone; its tab keeps running unseen.
    workbench.update(cx, |_, cx| cx.emit(AgentBenchEvent::Close(tabs[1])));
    cx.run_until_parked();
    draw(cx);
    let cards = sidebar.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Fix login".to_owned()]),
            (None, vec!["Weekly report".to_owned()]),
        ],
        "{cards:?}"
    );
    assert_eq!(shown(cx), vec![tabs[0]]);
    let all = workbench.read_with(cx, |w, cx| w.global_tabs(cx).len());
    assert_eq!(all, 2, "the chat closed keeps its tab");
}

/// Apple-style restrained, borderless sidebar drag interactions:
/// 1. Dragging a chat header's grip (`workbench-pane-grip-{group}`) onto the
///    center of another sidebar card dwells -> double-pulses (borderless) ->
///    **spring-loads** (switches the main canvas to that card while keeping the
///    drag active), letting the user glide onto the canvas and drop the chat on
///    an exact split edge (Left/Right/Top/Bottom).
/// 2. Dragging a chat header between sidebar cards smoothly slides cards apart
///    (zero blue lines / zero borders) to extract a session as its own
///    standalone card at that exact slot.
/// 3. Dragging a sidebar card (`CardDrag`) vacates its slot and smoothly slides
///    siblings like Apple Home Screen icons to rearrange live before drop.
#[gpui::test]
fn pane_header_grip_drags_into_sidebar_to_combine_or_split_between_cards(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let agent_sidebar = view.read_with(cx, |s, _| s.agent.sidebar.clone());
    let (alpha, beta, gamma) = sessions.update(cx, |s, cx| {
        let gamma = s.add_saved_session_for_test("Gamma", None);
        let beta = s.add_saved_session_for_test("Beta", None);
        let alpha = s.add_saved_session_for_test("Alpha", None);
        cx.notify();
        (alpha, beta, gamma)
    });
    // Initial sidebar order: `[Alpha, Beta, Gamma]`. Show `Alpha`.
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&alpha, w, cx));
    cx.run_until_parked();
    draw(cx);

    let dyn_bounds = |cx: &mut VisualTestContext, sel: String| {
        cx.debug_bounds(Box::leak(sel.into_boxed_str()))
    };

    let grip_of = |cx: &mut VisualTestContext, tab_id: crate::features::agent_bench::Id| {
        let group = workbench
            .read_with(cx, |w, cx| w.global_tabs(cx))
            .into_iter()
            .find(|t| t.tab == tab_id)
            .and_then(|t| t.group)
            .expect("tab must be visible in a pane group");
        let sel = format!("workbench-pane-grip-{group}");
        dyn_bounds(cx, sel.clone())
            .unwrap_or_else(|| panic!("missing grip selector {sel}"))
            .center()
    };

    let drag_to = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            from + point(px(-16.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };

    // 1. SPRING-LOAD FLOW: drag `Alpha`'s header grip onto `Beta`'s center
    //    -> dwell fires spring-load -> main canvas switches to `Beta` while the
    //    drag stays active -> glide right onto `Beta`'s pane on the main canvas
    //    and drop on its RIGHT edge -> `[Beta, Alpha]` side by side!
    let alpha_tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&alpha))[0];
    let alpha_grip = grip_of(cx, alpha_tab);
    let beta_row = cx.debug_bounds("agent-sidebar-row-1").unwrap();
    let beta_mid = beta_row.center();
    drag_to(cx, alpha_grip, beta_mid);
    assert!(
        dyn_bounds(cx, format!("agent-sidebar-spring-{beta}")).is_some(),
        "hovering a card's center activates quiet borderless spring-load state"
    );
    assert_eq!(
        agent_sidebar.read_with(cx, |sb, _| sb.spring_target()),
        Some((beta.clone(), false)),
        "spring-load begins in pre-fire dwell state"
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(alpha.clone()),
        "canvas stays on Alpha until spring-load dwell completes"
    );

    // Advance virtual clock past spring-load dwell (~510ms): canvas switches to Beta!
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        agent_sidebar.read_with(cx, |sb, _| sb.spring_target()),
        Some((beta.clone(), true)),
        "spring-load marks Beta as fired after dwell"
    );
    assert!(
        cx.update(|_, cx| cx.has_active_drag()),
        "spring-loading into Beta must keep the active drag held"
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(beta.clone()),
        "spring-load switches the main canvas to Beta automatically"
    );

    // Now glide the still-held `Alpha` pane over onto `Beta`'s pane on the main
    // canvas (right edge) and drop it there!
    let beta_group = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.group.is_some())
        .and_then(|t| t.group)
        .expect("Beta is shown on main canvas after spring-load");
    let beta_pane = dyn_bounds(cx, format!("workbench-group-content-{beta_group}")).unwrap();
    let beta_right = point(
        beta_pane.origin.x + beta_pane.size.width - px(24.),
        beta_pane.center().y,
    );
    cx.simulate_mouse_move(beta_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    cx.simulate_mouse_up(beta_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Beta".to_owned(), "Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
        ],
        "dropping spring-loaded Alpha onto Beta's right canvas edge combines [Beta, Alpha]: {cards:?}"
    );
    let combined_tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&beta));
    assert_eq!(combined_tabs.len(), 2);

    // 2. SLIDE-APART EXTRACT BETWEEN CARDS: drag `Alpha` OUT of `[Beta, Alpha]`
    //    to the top edge of `Gamma` (row 1) -> `Gamma` slides down by +stride
    //    opening a clean slot (no blue lines, no borders) -> drop extracts `Alpha`
    //    as its own standalone card BETWEEN `Beta` and `Gamma`: `[Beta, Alpha, Gamma]`.
    let alpha_in_split_grip = grip_of(cx, combined_tabs[1]);
    let gamma_row = cx.debug_bounds("agent-sidebar-row-1").unwrap();
    let gamma_top = point(gamma_row.center().x, gamma_row.origin.y + px(2.));
    drag_to(cx, alpha_in_split_grip, gamma_top);
    let gamma_offset = agent_sidebar.read_with(cx, |sb, _| {
        sb.drag_row_offset(&format!("card:{gamma}"))
    });
    assert!(
        (gamma_offset - crate::theme::sidebar_stride()).abs() < 0.5,
        "Gamma should slide down by one full row stride to open the slot, got {gamma_offset}"
    );
    cx.simulate_mouse_up(gamma_top, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Beta".to_owned()]),
            (None, vec!["Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
        ],
        "dropping Alpha in the opened slot extracts Alpha between Beta and Gamma: {cards:?}"
    );
    let shown_panes = workbench.read_with(cx, |w, cx| {
        w.global_tabs(cx)
            .into_iter()
            .filter(|t| t.group.is_some())
            .count()
    });
    assert_eq!(shown_panes, 1, "Beta stays cleanly open with 1 pane");

    // 3. LIVE APPLE-STYLE CARD REORDER (`CardDrag`): drag `Beta` (row 0) down
    //    onto `Gamma`'s slot (row 2) -> both `Alpha` and `Gamma` slide UP by
    //    -stride opening slot 2 at the bottom -> drop commits `[Alpha, Gamma, Beta]`.
    let beta_row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    let gamma_row = cx.debug_bounds("agent-sidebar-row-2").unwrap();
    drag_to(cx, beta_row.center(), gamma_row.center());
    let gamma_slide = agent_sidebar.read_with(cx, |sb, _| {
        sb.drag_row_offset(&format!("card:{gamma}"))
    });
    assert!(
        (gamma_slide + crate::theme::sidebar_stride()).abs() < 0.5,
        "dragging Beta down onto Gamma's slot should slide Gamma up by -stride, got {gamma_slide}"
    );
    cx.simulate_mouse_up(gamma_row.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let cards = sessions.read_with(cx, |s, _| s.cards_for_test());
    assert_eq!(
        cards,
        vec![
            (None, vec!["Alpha".to_owned()]),
            (None, vec!["Gamma".to_owned()]),
            (None, vec!["Beta".to_owned()]),
        ],
        "CardDrag rearranges live to the bottom slot: {cards:?}"
    );
}

/// A terminal is a process: its pane's close button ends it (a shell at its
/// prompt is idle, so nothing is asked) and it leaves its card for good.
#[gpui::test]
fn a_terminal_closes_from_its_pane_and_leaves_its_card(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = crate::features::settings::LeftSidebarLayout::ComputerGrid,
                cx,
            )
        })
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let tab = workbench.read_with(cx, |w, cx| w.global_tabs(cx)[0].clone());
    view.update_in(cx, |_, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, false, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        workbench.update(cx, |wb, cx| {
            wb.place(tab.group.unwrap(), Some(tab.tab), std::rc::Rc::new(item), cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows.len(), 1, "the terminal is listed: {rows:?}");
    // The session owns this action even in a sidebar without path headings.
    let bar = Box::leak(format!("workbench-pane-bar-{}", tab.group.unwrap()).into_boxed_str());
    let before = cx.debug_bounds(bar).unwrap().size.height;
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::ComputerRail
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(cx.debug_bounds(bar).unwrap().size.height, before);
    let pos = cx
        .debug_bounds(Box::leak(
            format!("workbench-pane-name-{}", tab.group.unwrap()).into_boxed_str(),
        ))
        .unwrap()
        .center();
    cx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("workbench-menu-copy-path").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    // Hovered, a terminal's name bar offers to close it.
    let group = tab.group.unwrap();
    let name: &'static str =
        Box::leak(format!("workbench-pane-name-{group}").into_boxed_str());
    let close: &'static str =
        Box::leak(format!("workbench-pane-close-{group}").into_boxed_str());
    let location = cx.debug_bounds(Box::leak(format!("workbench-pane-location-{group}").into_boxed_str()))
        .expect("a started session shows its location beside the title");
    let at = cx.debug_bounds(name).expect("the pane's name bar").center();
    // GPUI rounds the two font line boxes independently at compact sizes.
    assert!(
        (location.center().y - at.y).abs() < px(0.5),
        "location and pane title should share a centerline: {location:?} vs {at:?}",
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    let close = cx
        .debug_bounds(close)
        .expect("a terminal pane offers to close");
    cx.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows, vec![], "the closed terminal left its card");
    let tabs = workbench.read_with(cx, |w, cx| w.global_tabs(cx));
    assert!(tabs.iter().all(|t| t.tab != tab.tab), "{tabs:?}");
}

/// With the pointer anywhere in a pane, its bar offers, right to left, to
/// close it, a new chat under it and a new chat beside it. Closed, a new
/// chat never sent goes, and a conversation alone gives the window back to
/// a new chat while it stays listed; a new chat alone has nothing to close.
#[gpui::test]
fn a_pane_splits_and_closes_from_its_bar(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{AgentBenchEvent, Axis, Edge, PaneTree};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(900.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    let weekly = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let group_of = |cx: &mut VisualTestContext, tab| {
        workbench
            .read_with(cx, |w, cx| w.global_tabs(cx))
            .into_iter()
            .find(|t| t.tab == tab)
            .and_then(|t| t.group)
            .expect("the tab shows")
    };
    let selector = |name: &str, group| -> &'static str {
        Box::leak(format!("workbench-{name}-{group}").into_boxed_str())
    };
    let group = group_of(cx, weekly);
    let content = cx
        .debug_bounds(selector("group-content", group))
        .expect("the chat");
    cx.simulate_mouse_move(content.center(), None, Modifiers::none());
    draw(cx);
    let button = |cx: &mut VisualTestContext, name: &str| {
        cx.debug_bounds(selector(&format!("pane-{name}"), group))
            .unwrap_or_else(|| panic!("the pane offers {name}"))
    };
    let (right, down, close) = (
        button(cx, "split-right"),
        button(cx, "split-down"),
        button(cx, "close"),
    );
    assert!(
        right.origin.x < down.origin.x && down.origin.x < close.origin.x,
        "right to left: close, split down, split right"
    );

    // Split right: a new chat beside it.
    cx.simulate_click(right.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(tabs.len(), 2, "{tabs:?}");
    let beside = *tabs.iter().find(|t| **t != weekly).unwrap();
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(weekly)),
            second: Box::new(PaneTree::Pane(beside)),
        })),
        "{panes:?}"
    );

    // Split down, on the new chat: one under it.
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::Split {
            tab: beside,
            edge: Edge::Bottom,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    let under = *tabs
        .iter()
        .find(|t| **t != weekly && **t != beside)
        .expect("a third pane");
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&PaneTree::Split {
            axis: Axis::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(weekly)),
            second: Box::new(PaneTree::Split {
                axis: Axis::Vertical,
                ratio: 0.5,
                first: Box::new(PaneTree::Pane(beside)),
                second: Box::new(PaneTree::Pane(under)),
            }),
        })),
        "{panes:?}"
    );

    // Resolve the live header again after each reflow. A neighboring pane
    // must never receive the close meant for this one.
    let close_from_bar = |cx: &mut VisualTestContext, tab| {
        let group = group_of(cx, tab);
        let button = cx
            .debug_bounds(selector("pane-close", group))
            .expect("close in this pane's header");
        cx.simulate_click(button.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("workbench-close-dialog-confirm").is_none());
    };
    // The new chats never sent go when closed.
    close_from_bar(cx, under);
    let remaining = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&weekly) && remaining.contains(&beside));
    close_from_bar(cx, beside);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.tabs_for_test(&card)),
        [weekly]
    );
    assert_eq!(sessions.read_with(cx, |s, _| s.unsent_for_test()), 0);

    // Alone, the conversation closed makes way for a new chat; it stays
    // listed, its tab running unseen.
    close_from_bar(cx, weekly);
    let rows = sessions.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(
        rows,
        vec![(None, "Weekly report".into(), false)],
        "{rows:?}"
    );
    assert_ne!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card.clone())
    );
    assert_eq!(sessions.read_with(cx, |s, _| s.unsent_for_test()), 1);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.tabs_for_test(&card)),
        [weekly]
    );
    let new = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.group.is_some())
        .expect("the new chat shows");
    let group = new.group.unwrap();
    let content = cx
        .debug_bounds(selector("group-content", group))
        .expect("the new chat");
    cx.simulate_mouse_move(content.center(), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds(selector("pane-split-right", group)).is_none(),
        "a standalone unsent new chat carries no split chrome in its header"
    );
    assert!(
        cx.debug_bounds(selector("pane-split-down", group)).is_none(),
        "a standalone unsent new chat carries no split chrome in its header"
    );
    assert!(
        cx.debug_bounds(selector("pane-close", group)).is_none(),
        "a new chat alone has nothing to close"
    );
    let switch = cx
        .debug_bounds("launcher-switch-terminal")
        .expect("Switch to terminal sits in the bottom-right corner of an unsent new chat");
    assert!(
        switch.center().y > content.center().y && switch.center().x > content.center().x,
        "Switch to terminal sits in the bottom-right corner, leaving the top-right bar clean: switch={switch:?} content={content:?}"
    );
}

/// Pane header controls stay steady without hovering or flickering on keyboard
/// input, stay compact (`22×22px`) with a divider before the collapsed Computer
/// drawer button, and hide split directions immediately on frame 0 when the
/// pane becomes too narrow to halve.
#[gpui::test]
fn pane_header_actions_stay_steady_on_typing_and_react_to_narrow_width_immediately(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(820.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Design review", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);

    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let group = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.tab == tab)
        .and_then(|t| t.group)
        .expect("started chat shows in pane");
    let selector = |name: &str| -> &'static str {
        Box::leak(format!("workbench-pane-{name}-{group}").into_boxed_str())
    };

    // Hover reveals the actions without moving the title or changing hit targets.
    cx.simulate_keystrokes("a");
    draw(cx);
    let right = cx
        .debug_bounds(selector("split-right"))
        .expect("split-right stays steady without hover or keyboard flicker");
    let down = cx
        .debug_bounds(selector("split-down"))
        .expect("split-down stays steady without hover or keyboard flicker");
    let close = cx
        .debug_bounds(selector("close"))
        .expect("close stays steady without hover or keyboard flicker");
    assert!(
        f32::from(right.size.width) <= 22.5 && f32::from(close.size.width) <= 22.5,
        "pane actions stay compact (22px): right={right:?} close={close:?}"
    );
    assert!(right.origin.x < down.origin.x && down.origin.x < close.origin.x);

    // When the right Computer drawer is collapsed, a subtle hairline separates
    // secondary pane actions from the primary top-right Computer trigger.
    if let Some(computer) = cx.debug_bounds("toggle-right-sidebar") {
        let divider = cx
            .debug_bounds(selector("trailing-divider"))
            .expect("divider separates pane actions from collapsed Computer trigger");
        assert!(
            close.right() < divider.left() && divider.right() < computer.left(),
            "order: close ({close:?}) < divider ({divider:?}) < computer ({computer:?})"
        );
    }

    // Narrow the window so the pane cannot fit two 280px horizontal halves:
    // split-right hides on the very first draw frame (no stale-bounds lag),
    // while split-down and close stay available.
    cx.simulate_resize(size(px(640.), px(820.)));
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds(selector("split-right")).is_none(),
        "narrow pane hides split-right immediately on frame 0"
    );
    assert!(
        cx.debug_bounds(selector("split-down")).is_some(),
        "tall narrow pane keeps split-down available"
    );
    assert!(cx.debug_bounds(selector("close")).is_some());

    // Widening restores split-right immediately on frame 0.
    cx.simulate_resize(size(px(1200.), px(820.)));
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds(selector("split-right")).is_some(),
        "widening pane restores split-right immediately"
    );
}

#[gpui::test]
fn chat_title_follows_the_directory_while_open_and_after_reopening(cx: &mut TestAppContext) {
    use po_contracts::agent::contract::chat_directory::{DirectoryChanges, DirectoryEntry};
    let (view, cx) = setup_agent_view(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let bench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, _| {
        s.add_saved_session_for_test("First question", None)
    });
    let open = |cx: &mut VisualTestContext| {
        sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
        cx.run_until_parked();
        draw(cx);
    };
    let check = |cx: &mut VisualTestContext, expected: &str, saved: &str| {
        cx.run_until_parked();
        draw(cx);
        let tab = sessions.read_with(cx, |s, _| {
            let row = s.library().card(&card).unwrap();
            assert_eq!(row.title(), Some(expected));
            assert_eq!(row.sessions[0].title, saved);
            assert!(row.name.is_none());
            s.tabs_for_test(&card)[0]
        });
        assert_eq!(
            bench
                .read_with(cx, |b, cx| b.pane_title_for_test(tab, cx))
                .as_ref(),
            expected
        );
        tab
    };
    let publish = |cx: &mut VisualTestContext, title: &str| {
        let key = (
            crate::platform::paths::home_dir()
                .to_string_lossy()
                .into_owned(),
            "thread-First question".into(),
        );
        sessions.update(cx, |s, cx| {
            s.apply_directory(
                DirectoryChanges {
                    revision: 1,
                    entries: vec![DirectoryEntry {
                        key,
                        listed: true,
                        record: Some(("codex".into(), title.into(), String::new())),
                    }],
                },
                cx,
            )
        });
    };
    open(cx);
    check(cx, "First question", "First question");
    publish(cx, "Summary");
    check(cx, "Summary", "Summary");
    publish(cx, "New Codex session");
    check(cx, "New Codex session", "New Codex session");
    publish(cx, "Summary");
    publish(cx, " ");
    let tab = check(cx, "Summary", "Summary");
    bench.update(cx, |b, cx| b.close_tab(tab, cx));
    cx.run_until_parked();
    open(cx);
    check(cx, "Summary", "Summary");
    publish(cx, "My name");
    check(cx, "My name", "My name");
    sessions.update(cx, |s, cx| s.rename_card(&card, "", cx));
    check(cx, "My name", "My name");
}

/// When a tab goes, its session's kind says what that means: a chat that
/// ran sleeps (still listed, reopened when its card shows again), while a
/// terminal goes with its tab.
#[gpui::test]
fn a_closed_chat_tab_sleeps_and_its_card_reopens_it(cx: &mut TestAppContext) {
    use crate::app::sessions::{AgentState, State};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    assert_eq!(sessions.read_with(cx, |s, _| s.states_for_test(&card)), vec![None]);
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    assert!(sessions.read_with(cx, |s, _| s.is_open_for_test(&card)));
    let state = sessions.read_with(cx, |s, _| s.states_for_test(&card))[0];
    assert!(
        matches!(
            state,
            Some(State::Agent(AgentState::Idle | AgentState::Failed))
        ),
        "{state:?}"
    );

    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    workbench.update(cx, |w, cx| w.close_tab(tab, cx));
    cx.run_until_parked();
    draw(cx);
    let rows = sessions.read_with(cx, |s, _| s.rows_for_test());
    assert!(rows.iter().any(|r| r.1 == "Weekly report"), "it sleeps, still listed: {rows:?}");
    assert!(!sessions.read_with(cx, |s, _| s.is_open_for_test(&card)));
    assert_eq!(sessions.read_with(cx, |s, _| s.states_for_test(&card)), vec![None]);

    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    assert!(sessions.read_with(cx, |s, _| s.is_open_for_test(&card)), "shown, it reopens");
}

/// Only the grip on a pane's mark picks the pane up: the mark turns into it
/// on hover. A press on the pane's name, the window's title bar, never
/// does, so moving the window never moves a pane.
#[gpui::test]
fn only_the_grip_on_its_mark_picks_a_pane_up(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Weekly report", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let group = workbench
        .read_with(cx, |w, cx| w.global_tabs(cx))
        .into_iter()
        .find(|t| t.tab == tab)
        .and_then(|t| t.group)
        .expect("the chat shows");
    let selector = |name: &str| -> &'static str {
        Box::leak(format!("workbench-pane-{name}-{group}").into_boxed_str())
    };
    let drag = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            at + point(px(60.), px(40.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        let dragging = cx.update(|_, cx| cx.has_active_drag());
        cx.simulate_mouse_up(
            at + point(px(60.), px(40.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.run_until_parked();
        draw(cx);
        dragging
    };
    let moves = || crate::features::window_chrome::WINDOW_MOVES.with(|n| n.get());
    let before = moves();
    let name = cx
        .debug_bounds(selector("name"))
        .expect("the pane's name")
        .center();
    assert!(
        !drag(cx, name),
        "the name is the window's title bar, not a handle"
    );
    if crate::platform::conventions::Conventions::current().native_nonclient_window_controls {
        assert_eq!(
            moves(),
            before,
            "native non-client title bar leaves dragging to OS WindowControlArea::Drag"
        );
    } else {
        assert_eq!(moves(), before + 1, "a press on the name moves the window");
    }
    let grip = cx
        .debug_bounds(selector("grip"))
        .expect("the pane's grip")
        .center();
    assert!(drag(cx, grip), "the grip picks the pane up");
}

/// A divider the user lets go of keeps its place: the card's layout takes
/// the new sizes, and they show again when the card comes back.
#[gpui::test]
fn a_card_keeps_the_sizes_its_dividers_were_dragged_to(cx: &mut TestAppContext) {
    use crate::features::agent_bench::{Axis, Edge, PaneTree, AgentBenchEvent};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let (fix, weekly, other) = sessions.update(cx, |s, cx| {
        let other = s.add_saved_session_for_test("Other", None);
        let weekly = s.add_saved_session_for_test("Weekly report", None);
        let fix = s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        (fix, weekly, other)
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    let fix_tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&fix))[0];
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: weekly.clone(),
            target: fix_tab,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&fix));
    // The user drags the divider to 70% and lets go.
    let dragged = PaneTree::Split {
        axis: Axis::Horizontal,
        ratio: 0.7,
        first: Box::new(PaneTree::Pane(tabs[0])),
        second: Box::new(PaneTree::Pane(tabs[1])),
    };
    workbench.update(cx, |w, cx| {
        w.show_panes(Some(&dragged), Some(tabs[0]), cx);
        cx.emit(AgentBenchEvent::GlobalPanesResized);
    });
    cx.run_until_parked();
    // Away to another card and back: the sizes are the card's.
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&other, w, cx));
    cx.run_until_parked();
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&fix, w, cx));
    cx.run_until_parked();
    let panes = workbench.read_with(cx, |w, _| w.shown_panes());
    assert!(
        panes.as_ref().is_some_and(|p| p.same(&dragged)),
        "{panes:?}"
    );
}

/// Switching between the IDE View's `Files` outer shell and the ADE View's
/// `Agent` outer shell via Settings → Experimental Features → View swaps
/// left/main/right outer shells and theme stage live without putting any
/// switcher in the Header, while keeping all underlying kernel entities alive.
#[gpui::test]
fn switching_between_files_and_agent_views_swaps_outer_shells_while_preserving_kernels(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::{Page, WorkspaceView};
    use crate::ui::appearance::ActiveAppearance as _;

    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));

    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("README.md");
    std::fs::write(&note, "# Unified PuppyOne\n").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "workspace opened", &|s, cx| {
        s.workspace_root(cx).is_some()
    });
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFile("README.md".into())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "document opened", &|s, cx| {
        s.files(cx).opened().is_some()
    });
    draw(cx);

    // 1. Default startup is Puppy One's Files outer shell, with NO view switcher in Header.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Files);
        let t = cx.palette();
        assert_eq!(t.agent(), t.auxiliary());
        assert!(!s.agent.bench.read(cx).is_global_tabs());
    });
    assert!(cx.debug_bounds("agent-sidebar").is_none());
    assert!(cx.debug_bounds("workspace-view-switcher").is_none());
    assert!(cx.debug_bounds("header-changes").is_some());

    // Capture live entity IDs to prove kernels are shared and never recreated.
    let (wb_id, explorer_id, editor_id, docs_id) = view.read_with(cx, |s, _| {
        (
            s.agent.bench.entity_id(),
            s.explorer.view.entity_id(),
            s.editor.entity_id(),
            s.session.docs.entity_id(),
        )
    });

    // 2. Open Settings → Experimental Features and choose the ADE View.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    super::appearance_settings::click_appearance(cx, "appearance-workspace");
    let switch_on = cx
        .debug_bounds("workspace-view-Agent")
        .expect("the ADE View heads Experimental Features");
    cx.simulate_click(switch_on.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Agent);
        let t = cx.palette();
        assert_eq!(t.agent(), t.canvas);
        assert!(s.agent.bench.read(cx).is_global_tabs());
        assert_eq!(s.editor.read(cx).chrome_inset(cx), 0.);
        assert!(s.files(cx).opened().is_some(), "open document survives switch");
        assert_eq!(s.agent.bench.entity_id(), wb_id);
        assert_eq!(s.explorer.view.entity_id(), explorer_id);
        assert_eq!(s.editor.entity_id(), editor_id);
        assert_eq!(s.session.docs.entity_id(), docs_id);
    });
    assert!(
        cx.debug_bounds("agent-sidebar").is_some(),
        "Agent view swaps left outer shell to AgentSidebarColumn"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar").is_some(),
        "Agent view paints top-right Inspector toggle"
    );
    assert!(
        cx.debug_bounds("workspace-view-switcher").is_none(),
        "Agent view has no view switcher in Header"
    );
    assert!(
        cx.debug_bounds("header-changes").is_none(),
        "Agent view hides Files-shell header clutter"
    );

    // 3. Re-open Settings → Experimental Features and choose the IDE View -> back to Files shell.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    super::appearance_settings::click_appearance(cx, "appearance-workspace");
    let switch_off = cx
        .debug_bounds("workspace-view-Files")
        .expect("the IDE View stays reachable in Experimental Features");
    cx.simulate_click(switch_off.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Files);
        let t = cx.palette();
        assert_eq!(t.agent(), t.auxiliary());
        assert!(!s.agent.bench.read(cx).is_global_tabs());
        assert!(s.files(cx).opened().is_some(), "open document survives round-trip");
        assert_eq!(s.agent.bench.entity_id(), wb_id);
        assert_eq!(s.explorer.view.entity_id(), explorer_id);
        assert_eq!(s.editor.entity_id(), editor_id);
        assert_eq!(s.session.docs.entity_id(), docs_id);
    });
    assert!(cx.debug_bounds("agent-sidebar").is_none());
    assert!(cx.debug_bounds("workspace-view-switcher").is_none());
    assert!(cx.debug_bounds("header-changes").is_some());
}

#[gpui::test]
fn agent_sidebar_settings_reaches_appearance_without_an_account(cx: &mut TestAppContext) {
    use po_client::cloud_access::account::{Status, sign_in_fixture};
    use crate::features::cloud::account;
    use crate::features::settings::{LeftSidebarLayout, Page};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let open_settings = |cx: &mut VisualTestContext| {
        let settings = cx
            .debug_bounds("agent-sidebar-settings")
            .expect("Settings is always available in the Agent sidebar");
        cx.simulate_click(settings.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("cloud-sign-in-dialog").is_none());
        view.read_with(cx, |s, cx| {
            assert!(s.has_dialog("Task(Settings)", cx));
            assert!(s.dialogs.read(cx).settings.read(cx).page_shown(Page::General));
        });
    };

    // No account service at all, including while the account is restoring.
    assert!(cx.debug_bounds("agent-sidebar-sign-in").is_none());
    assert!(cx.debug_bounds("agent-sidebar-account").is_none());
    open_settings(cx);
    command(&view, cx, Command::Escape);

    let (broker, browser, control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed out", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    for layout in [
        LeftSidebarLayout::Tree,
        LeftSidebarLayout::MachineSections,
        LeftSidebarLayout::TwoLine,
        LeftSidebarLayout::ComputerRail,
        LeftSidebarLayout::ComputerGrid,
        LeftSidebarLayout::Arc,
    ] {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(|p| p.experimental.left_sidebar_layout = layout, cx)
            });
        });
        cx.run_until_parked();
        draw(cx);
        let settings = cx.debug_bounds("agent-sidebar-settings").unwrap();
        let login = cx.debug_bounds("agent-sidebar-sign-in").unwrap();
        assert!(login.right() <= settings.left(), "{layout:?}");
        assert!(settings.left() - login.right() <= px(6.), "{layout:?}");
        assert!(settings.bottom() <= cx.update(|w, _| w.viewport_size().height));
        assert!(login.bottom() <= cx.update(|w, _| w.viewport_size().height));
    }
    open_settings(cx);
    let appearance = cx.debug_bounds("settings-nav-Appearance").unwrap();
    cx.simulate_click(appearance.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("enter-creative-mode").is_some());
    assert_eq!(control.starts(), 0);
}

#[gpui::test]
fn organization_footer_shows_owner_hours_and_opens_billing(cx: &mut TestAppContext) {
    use crate::features::cloud;
    use serde_json::json;

    let (view, cx) = setup_agent_view(cx);
    let fallback = with_catalog(cloud_project_responder());
    let (broker, browser, _live) = po_client::cloud_access::account::responding_live_account_fixture(
        std::sync::Arc::new(move |r| {
            Ok(match r.path.as_str() {
                "/organizations/" => json!([
                    {"id":"org-personal","name":"Personal","is_default":true,"role":"owner","can_create_projects":true,"can_manage_space":true},
                    {"id":"org-team","name":"Design","role":"member","billing_plan_id":"enterprise_v2","can_create_projects":false}
                ]),
                "/organizations/org-personal/access" => json!({
                    "org_id":"org-personal","user_id":"alice","role":"owner","can_manage_billing":true
                }),
                "/billing/catalog" => json!({"schema_version":"1.0","runtime":{"unit_seconds":60},
                    "plans":[{"id":"team_v2","name":"Team","public":true,"purchasable":true,
                    "currency":"USD","price_per_seat_cents":2000,"seats":{"minimum":1,"maximum":14}}]}),
                "/billing/organizations/org-personal/summary" => json!({
                    "org_id":"org-personal","plan_id":"team_v2","status":"active","seat_quantity":1,
                    "current_period_end":"2027-01-01T12:00:00Z"
                }),
                "/billing/organizations/org-personal/usage" => json!({"runtime":{
                    "org_id":"org-personal","allowance":{"granted_units":2400,"consumed_units":1860,
                    "reserved_units":60,"unit_seconds":60,"resets_at":"2027-01-01T12:00:00Z"}
                }}),
                _ => return fallback(r),
            })
        }),
    );
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| {
                p.experimental.cloud_workspace = true;
                p.experimental.payments = true;
            }, cx)
        });
        cloud::account::install_fixture(broker, browser, cx);
    });
    settle_cloud(&view, cx, "active organization", &|_, cx| {
        cloud::active_organization(cx).is_some_and(|o| o.id == "org-personal")
    });
    let trigger = cx.debug_bounds("agent-sidebar-account").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while cx.debug_bounds("ade-hours-meter").is_none() {
        assert!(std::time::Instant::now() < deadline, "owner hours did not load");
        cx.run_until_parked();
        draw(cx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(cx);
    let header = cx.debug_bounds("ade-workspace-switcher").unwrap();
    let meter = cx.debug_bounds("ade-hours-meter").unwrap();
    let remaining = cx.debug_bounds("ade-hours-meter-left").unwrap();
    let plan = cx.debug_bounds("ade-account-plan").unwrap();
    let members = cx.debug_bounds("ade-account-members").unwrap();
    let account = cx.debug_bounds("ade-account-sign-out").unwrap();
    assert!(account.size.width <= px(300.) && meter.size.width <= px(276.));
    assert!(header.bottom() <= remaining.top() && remaining.bottom() <= meter.top());
    assert!((remaining.left() - meter.left()).abs() <= px(1.));
    assert_eq!(meter.size.height, px(6.));
    assert!(meter.bottom() <= plan.top() && plan.bottom() <= members.top());
    assert!(members.bottom() <= account.top());
    assert_eq!(header.left(), account.left());
    assert_eq!(header.right(), plan.right());
    assert_eq!(plan.size.width, account.size.width);
    assert!(cx.debug_bounds("ade-hours-meter-remaining-7").is_some());
    assert!(cx.debug_bounds("ade-hours-meter-remaining-8").is_none());
    assert!(
        cx.debug_bounds("account-organization-org-personal")
            .is_none()
    );
    assert!(cx.debug_bounds("account-organization-org-team").is_none());
    assert!(cx.debug_bounds("ade-account-upgrade").is_none());
    assert!(cx.debug_bounds("ade-account-topup").is_none());
    cx.simulate_click(plan.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.has_dialog("Task(Settings)", cx)));
    assert!(cx.debug_bounds("ade-hours-meter").is_none());
}

#[gpui::test]
fn agent_view_shared_user_account_footer_signs_in_and_opens_account_menu(
    cx: &mut TestAppContext,
) {
    use po_client::cloud_access::account::{Status, sign_in_fixture};
    use crate::features::cloud::account;

    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = crate::features::settings::LeftSidebarLayout::ComputerGrid,
                cx,
            )
        })
    });
    // 1. Signed-out state: ADE sidebar renders the shared Sign in footer row
    //    and opens the shared CloudSignInDialog on click.
    let (broker, browser, control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-out account", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    draw(cx);
    let sign_in_row = cx
        .debug_bounds("agent-sidebar-sign-in")
        .expect("ADE sidebar paints shared Sign in footer when signed out");
    assert!(cx.debug_bounds("agent-sidebar-account").is_none());
    assert!(cx.debug_bounds("agent-sidebar-cloud-projects").is_none());

    cx.simulate_click(sign_in_row.center(), Modifiers::none());
    draw(cx);
    assert_eq!(control.starts(), 0);
    assert!(
        cx.debug_bounds("cloud-sign-in-dialog").is_some(),
        "clicking Sign in in ADE sidebar opens the shared Sign-In dialog"
    );
    command(&view, cx, Command::Escape);
    draw(cx);

    // 2. The single avatar opens the organization first and the account on demand.
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-in account", &|_, cx| {
        account::status(cx) == Some(Status::Authenticated) && account::has_account(cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-sign-in").is_none());
    let account_row = cx
        .debug_bounds("agent-sidebar-account")
        .expect("ADE sidebar paints shared signed-in Account footer");
    let avatar = cx.debug_bounds("agent-sidebar-account-avatar").unwrap();
    let os = cx
        .debug_bounds("agent-sidebar-rail-header-os-local")
        .unwrap();
    assert_eq!(avatar.center().x, os.center().x);
    assert_eq!(avatar.center(), account_row.center());
    assert!(cx.debug_bounds("agent-sidebar-account-name").is_none());
    let settings_btn = cx
        .debug_bounds("agent-sidebar-settings")
        .expect("Settings button sits directly beside the account trigger in the footer");
    assert_eq!(account_row.size, settings_btn.size);
    assert!(settings_btn.left() - account_row.right() <= px(6.));
    assert!(
        account_row.right() <= settings_btn.left(),
        "Settings sits to the right of the account trigger: account={account_row:?}, settings={settings_btn:?}"
    );
    assert_eq!(
        cx.debug_bounds("agent-sidebar-account-footer")
            .unwrap()
            .size
            .height,
        px(52.)
    );
    // Clicking the trailing Settings button directly opens Settings without opening the account menu.
    cx.simulate_click(settings_btn.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.has_dialog("Task(Settings)", cx));
    });
    command(&view, cx, Command::Escape);
    draw(cx);
    cx.simulate_click(account_row.center(), Modifiers::none());
    draw(cx);
    draw(cx);
    let email = cx
        .update(|_, cx| account::snapshot(cx))
        .and_then(|s| s.account)
        .map(|a| a.email)
        .expect("signed-in account email");
    assert!(!email.is_empty());
    assert!(cx.debug_bounds("ade-account-topup").is_none());
    let sign_out_bounds = cx
        .debug_bounds("ade-account-sign-out")
        .expect("the email and Sign out stay in the first menu");
    assert!(cx.debug_bounds("ade-account-plan").is_none());
    assert!(cx.debug_bounds("ade-hours-meter").is_none());
    cx.simulate_click(sign_out_bounds.center(), Modifiers::none());
    settle_cloud(&view, cx, "signed out via ADE sidebar menu", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut) && !account::has_account(cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-account").is_none());
    assert!(cx.debug_bounds("agent-sidebar-sign-in").is_some());
}

#[gpui::test]
fn cloud_catalog_grid_retry_restores_computers_without_switching_accounts(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use crate::features::settings::LeftSidebarLayout;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let down = Arc::new(AtomicBool::new(true));
    let unavailable = down.clone();
    let respond = with_catalog(cloud_project_responder());
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(Arc::new(move |request| {
            if request.path == "/projects/" && unavailable.load(Ordering::SeqCst) {
                return Err(po_client::cloud_access::account::Error::Unavailable);
            }
            respond(request)
        }));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "catalog failure", &|s, cx| {
        s.cloud.read(cx).catalog.read(cx).refresh_failed
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-machine-local")
            .is_some()
    );
    down.store(false, Ordering::SeqCst);
    let retry = cx.debug_bounds("agent-sidebar-cloud-retry").unwrap();
    cx.simulate_click(retry.center(), Modifiers::none());
    settle_cloud(&view, cx, "cloud computer recovered", &|s, cx| {
        !s.cloud.read(cx).catalog.read(cx).projects().is_empty()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-machine-project-a")
            .is_some()
    );
    assert!(cx.debug_bounds("agent-sidebar-cloud-retry").is_none());
}

#[gpui::test]
fn agent_view_lists_cloud_projects_switches_to_cloud_and_returns_to_this_mac(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog hydrated in ADE view", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    assert!(cx.debug_bounds("agent-sidebar-machine").is_some());
    assert!(cx.debug_bounds("agent-sidebar-cloud-projects").is_some());
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("ADE sidebar lists signed-in Cloud Project alongside This Mac");

    // Clicking the Cloud Machine's disclosure chevron ONLY toggles
    // expand/collapse and does NOT switch the main canvas or hosted workspace;
    // hovering reveals the `+` button, and clicking `+` opens a blank new chat
    // on that Cloud Machine.
    let cloud_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-project-a")
        .expect("Cloud Machine heading displays its expand/collapse chevron beside the name");
    cx.simulate_click(cloud_chevron.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none(),
            "clicking a Cloud Machine chevron must only expand/collapse, not switch pages"
        );
    });
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-project-a")
        .expect("Cloud Machine heading displays its expand/collapse chevron beside the name");
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("hovering a Cloud Machine heading shows its `+` new-chat button");
    assert!(
        cloud_chevron.right() <= cloud_plus.left(),
        "`+` action stays anchored at the far right, to the right of the name chevron"
    );
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("project-preparation").is_none(),
        "ADE sidebar Cloud Machine `+` switch must not trigger full-window loading overlay"
    );
    settle_cloud(&view, cx, "hosted Cloud Project entered in ADE view", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).hosted_project().as_deref() == Some("project-a")
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.agent.launcher.read(cx).is_hosted());
        assert_eq!(s.hosted_project(cx).as_deref(), Some("project-a"));
    });

    // Clicking This Mac's disclosure chevron only toggles expand/collapse;
    // hovering reveals its `+` button, and clicking `+` opens a blank new chat on This Mac.
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac machine header");
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("This Mac heading displays its expand/collapse chevron beside the name");
    cx.simulate_click(local_chevron.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.hosted_project(cx).as_deref(),
            Some("project-a"),
            "clicking This Mac chevron must only fold/unfold, not switch away from Cloud"
        );
    });
    cx.simulate_mouse_move(this_mac.center(), None, Modifiers::none());
    draw(cx);
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("This Mac heading displays its expand/collapse chevron beside the name");
    let local_plus = cx
        .debug_bounds("agent-sidebar-new-chat-local")
        .expect("hovering This Mac heading shows its `+` new-chat button");
    assert!(
        local_chevron.right() <= local_plus.left(),
        "This Mac `+` action stays anchored at the far right, to the right of the name chevron"
    );
    cx.simulate_click(local_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to local This Mac workspace", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.launcher.read(cx).is_hosted());
        assert!(s.hosted_project(cx).is_none());
    });
}

#[gpui::test]
fn ade_homepage_place_picker_switches_between_this_mac_and_cloud_computer(
    cx: &mut TestAppContext,
) {
    use po_client::cloud_access::account::{Status, sign_in_fixture};
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    // 1. Signed-out state: Cloud computer row offers Set up and opens Sign-In.
    let (broker, browser, _control) = sign_in_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-out account", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    draw(cx);
    let trigger = cx
        .debug_bounds("launcher-folder")
        .expect("ADE homepage place trigger renders");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let setup = cx
        .debug_bounds("place-cloud-setup")
        .expect("Cloud computer offers Set up when not signed in");
    assert!(cx.debug_bounds("place-machine-cloud").is_none());
    cx.simulate_click(setup.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("cloud-sign-in-dialog").is_some(),
        "clicking Set up opens Cloud sign-in dialog"
    );
    command(&view, cx, Command::Escape);
    draw(cx);

    // 2. Signed-in with Cloud enabled: Cloud computer is ready with its projects.
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog hydrated for place picker", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("place-cloud-setup").is_none());
    assert!(cx.debug_bounds("place-machine-cloud").is_some());
    assert!(cx.debug_bounds("place-cloud-add-folder").is_some());
    let cloud_project = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("Cloud Machine listed directly in place menu");
    cx.simulate_click(cloud_project.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("project-preparation").is_none(),
        "switching to a Cloud Machine on ADE blank chat must not cover the window with loading"
    );
    assert!(
        cx.debug_bounds("launcher-page").is_some(),
        "ADE blank chat stays live and mounted while Cloud Machine connects silently"
    );
    assert!(
        cx.debug_bounds("launcher-cloud-status").is_some(),
        "Cloud Machine status indicator renders beside the computer name on the click frame"
    );
    assert!(
        cx.debug_bounds("launcher-place-livery").is_some(),
        "Cloud Machine tray wears its per-computer livery banner on the click frame"
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.launcher.read(cx).effective_cloud_project().as_deref(),
            Some("project-a")
        );
    });
    settle_cloud(&view, cx, "entered hosted Cloud project via place picker", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).hosted_project().as_deref() == Some("project-a")
    });
    draw(cx);

    // 3. Hosted Cloud launcher in ADE View keeps the place trigger and returns
    //    cleanly to This Mac from inside the same menu.
    let trigger = cx
        .debug_bounds("launcher-folder")
        .expect("ADE place trigger stays visible on hosted Cloud launcher");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let this_mac = cx
        .debug_bounds("place-machine-local")
        .expect("This Mac row in place menu");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac via place picker", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.launcher.read(cx).is_hosted());
        assert!(s.hosted_project(cx).is_none());
    });
}

#[gpui::test]
fn ade_blank_composer_zero_rebuild_and_hot_machine_pool_roundtrip(cx: &mut TestAppContext) {
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    // Record the initial blank launcher tab and its exact TextInput EntityId,
    // and type a draft message before switching Machines.
    let (initial_tab, initial_input_id) = view.update(cx, |s, cx| {
        let (_, tab) = s
            .agent
            .bench
            .read(cx)
            .active_blank_launcher()
            .expect("blank launcher mounted on This Mac");
        let input = s
            .agent
            .launcher
            .read(cx)
            .tab_input(tab)
            .expect("TextInput created on blank launcher");
        input.update(cx, |ti, cx| ti.set_text("keep my draft alive", cx));
        (tab, input.entity_id())
    });
    draw(cx);

    // 1. Switch blank composer from This Mac -> Cloud Machine `project-a` via place picker.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let cloud_row = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("project-a in place menu");
    cx.simulate_click(cloud_row.center(), Modifiers::none());
    draw(cx);

    // Immediately on click frame (while connecting silently): ZERO tab/TextInput rebuild!
    assert!(cx.debug_bounds("project-preparation").is_none());
    assert!(cx.debug_bounds("launcher-cloud-status").is_some());
    assert!(cx.debug_bounds("launcher-place-livery").is_some());
    let members_while_connecting = cx
        .debug_bounds("launcher-cloud-members")
        .expect("right-side user logo renders on Frame 0 while connecting (no pop-in after load)");
    view.read_with(cx, |s, cx| {
        let (_, tab) = s
            .agent
            .bench
            .read(cx)
            .active_blank_launcher()
            .expect("same blank launcher stays mounted while connecting");
        let input = s.agent.launcher.read(cx).tab_input(tab).expect("TextInput");
        assert_eq!(tab, initial_tab, "switching to Cloud must not recreate launcher tab");
        assert_eq!(
            input.entity_id(),
            initial_input_id,
            "switching to Cloud must not recreate TextInput"
        );
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });

    // Wait for `project-a` to reach `Live` in MachinePool.
    settle_cloud(&view, cx, "project-a live in MachinePool", &|s, cx| {
        s.agent.launcher.read(cx).is_cloud_live("project-a")
            && s.hosted_project(cx).as_deref() == Some("project-a")
    });
    draw(cx);
    let members_when_live = cx
        .debug_bounds("launcher-cloud-members")
        .expect("right-side user logo stays mounted once Cloud Machine is live");
    assert!(
        (members_while_connecting.origin.y - members_when_live.origin.y).abs() < px(0.5)
            && (members_while_connecting.size.height - members_when_live.size.height).abs()
                < px(0.5),
        "right-side user logo keeps steady geometry from connecting through live: connecting={members_while_connecting:?} live={members_when_live:?}"
    );
    view.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(tab, initial_tab);
        assert_eq!(
            input.entity_id(),
            initial_input_id,
            "completing silent Cloud connect must not rebuild TextInput"
        );
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });

    assert!(
        cx.debug_bounds("toggle-right-sidebar-cloud").is_some(),
        "switching to Cloud Computer switches the top-right toggle to the Cloud emblem"
    );
    // 2. Switch back to This Mac via its `+` button: TextInput & draft survive AND `project-a` stays Live in pool!
    let this_mac = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac header");
    cx.simulate_mouse_move(this_mac.center(), None, Modifiers::none());
    draw(cx);
    let local_plus = cx
        .debug_bounds("agent-sidebar-new-chat-local")
        .expect("This Mac `+` button");
    cx.simulate_click(local_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-cloud-members").is_none(),
        "returning to This Mac clears the right-side Cloud user logo"
    );
    assert!(
        cx.debug_bounds("toggle-right-sidebar-local").is_some(),
        "returning to This Mac restores the local computer emblem on the top-right toggle"
    );
    view.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_ne!(
            tab, initial_tab,
            "the Cloud draft must remain on its own tab"
        );
        assert_ne!(input.entity_id(), initial_input_id);
        assert!(
            input.read(cx).text().is_empty(),
            "the Mac cannot inherit the Cloud prompt"
        );
        assert!(
            s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "returning to This Mac must keep project-a hot in MachinePool"
        );
    });

    // 3. Switch back to `project-a` via its `+` button: 0ms HOT HIT on frame 1 (before any settle_cloud)!
    let cloud_sidebar_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a header in ADE sidebar");
    cx.simulate_mouse_move(cloud_sidebar_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` button in ADE sidebar");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("toggle-right-sidebar-cloud").is_some(),
        "hot return to Cloud Computer switches the top-right toggle back to Cloud immediately"
    );
    view.read_with(cx, |s, cx| {
        assert!(
            s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "project-a stays Live on instant return"
        );
        assert_eq!(
            s.agent.launcher.read(cx).hosted_project().as_deref(),
            Some("project-a"),
            "hot MachinePool hit activates Cloud Machine on frame 1 with zero reconnect wait"
        );
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(tab, initial_tab);
        assert_eq!(input.entity_id(), initial_input_id);
        assert_eq!(input.read(cx).text(), "keep my draft alive");
    });
}

#[gpui::test]
fn ade_cloud_sessions_unify_into_library_spaces_and_split_cards(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::SessionSummary;
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::agent_compute::{
        global_computer_agents, testing as computer_testing,
    };
    use crate::features::cloud::{CatalogState, account};

    let base = with_catalog(cloud_project_responder());
    let responder: po_client::cloud_access::account::Responder =
        std::sync::Arc::new(move |request| base(request));
    let comp = computer_testing::computer(true, &[]);
    comp.host.seed_session(
        SessionSummary {
            id: "cloud-team-1".into(),
            title: Some("Cloud Standup".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-03T02:00:00Z".into(),
            ..SessionSummary::default()
        },
        Vec::new(),
    );
    comp.host.seed_session(
        SessionSummary {
            id: "cloud-priv-1".into(),
            title: Some("Cloud Investigation".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-03T01:00:00Z".into(),
            ..SessionSummary::default()
        },
        Vec::new(),
    );

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        let store = global_computer_agents(cx);
        computer_testing::install(&store, &comp, cx);
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a listed in ADE sidebar");
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` action");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "cloud sessions reconciled into Sessions Library", &|s, cx| {
        let machine = Machine::cloud("project-a");
        s.agent
            .sessions
            .read(cx)
            .listed_rows(&Place::loose(machine))
            .len()
            == 2
    });
    draw(cx);

    // Both server-synced Cloud sessions live inside unified Sessions::Library under Machine::Cloud("project-a"),
    // render as unified sidebar rows, and support user-created Cloud Spaces + multi-pane split Cards.
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(cx.debug_bounds("agent-sidebar-row-1").is_some());

    let (cloud_space_id, team_card_id) = view.update(cx, |s, cx| {
        let machine = Machine::cloud("project-a");
        let rows = s
            .agent
            .sessions
            .read(cx)
            .listed_rows(&Place::loose(machine.clone()));
        assert_eq!(rows.len(), 2);
        let team_card = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("cloud-team-1"))
            .expect("Team Channel reconciled")
            .clone();
        let priv_card = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("cloud-priv-1"))
            .expect("Private Cloud session reconciled")
            .clone();
        assert_eq!(team_card.title(), Some("Cloud Standup"));
        assert_eq!(priv_card.title(), Some("Cloud Investigation"));
        assert_eq!(
            s.agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::Local))
                .len(),
            0,
            "Cloud sessions never leak into This Mac"
        );

        let space_id = s.agent.sessions.update(cx, |sess, cx| {
            sess.new_space(
                machine.clone(),
                "Cloud Ops".into(),
                Some(team_card.id.clone()),
                cx,
            )
        });
        // Move private session card into the same Cloud Space and archive works cleanly.
        s.agent.sessions.update(cx, |sess, cx| {
            sess.move_card(
                &priv_card.id,
                Place {
                    machine,
                    space: Some(space_id.clone()),
                },
                None,
                cx,
            );
        });
        (space_id, team_card.id)
    });
    draw(cx);

    // Space heading and both Cloud cards render under project-a's Cloud Space.
    let heading_selector: &'static str =
        Box::leak(format!("agent-sidebar-heading-{cloud_space_id}").into_boxed_str());
    assert!(
        cx.debug_bounds(heading_selector).is_some(),
        "Cloud Machine Space renders in ADE sidebar"
    );
    view.read_with(cx, |s, cx| {
        let in_space = s.agent.sessions.read(cx).listed_rows(&Place {
            machine: Machine::cloud("project-a"),
            space: Some(cloud_space_id.clone()),
        });
        assert_eq!(in_space.len(), 2);
        assert!(in_space.iter().any(|c| c.id == team_card_id));
    });
}

#[gpui::test]
fn right_clicking_a_computer_customizes_its_name_shape_and_color(cx: &mut TestAppContext) {
    use crate::ui::components::{COMPUTER_COLORS, ComputerShape};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);

    // Right-click This Mac heading to open its context menu.
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading renders");
    cx.simulate_mouse_down(heading.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(heading.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let customize_item = cx
        .debug_bounds("agent-sidebar-customize-computer")
        .expect("Customize… menu item appears on right-click");
    cx.simulate_click(customize_item.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    assert!(
        cx.debug_bounds("agent-sidebar-customize-sheet").is_some(),
        "floating customization sheet opens"
    );

    // Pick 1984 Macintosh shape and Steel Blue quiet swatch.
    let mac1984 = cx
        .debug_bounds("computer-shape-mac1984")
        .expect("1984 Macintosh shape button");
    cx.simulate_click(mac1984.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let steel_blue = cx
        .debug_bounds("computer-color-1")
        .expect("Steel Blue quiet color swatch");
    cx.simulate_click(steel_blue.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        let saved = s
            .agent
            .sessions
            .read(cx)
            .library()
            .computer_identities
            .get("local")
            .cloned()
            .expect("local computer identity persisted");
        assert_eq!(saved.shape, ComputerShape::Mac1984);
        assert_eq!(saved.color, COMPUTER_COLORS[1]);
    });

    // Escape closes the customization sheet cleanly.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-customize-sheet").is_none(),
        "Escape dismisses the customization sheet"
    );
}

#[gpui::test]
fn ade_team_cloud_visibility_badges_composer_toggle_and_lock_unlock_flow(
    cx: &mut TestAppContext,
) {
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{Arc, Mutex};

    let patch_calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new({
        let patch_calls = patch_calls.clone();
        move |request| {
            if request.path.ends_with("/organizations/") {
                return Ok(serde_json::json!({"code": 0, "data": [
                    {
                        "id": "org-personal",
                        "name": "Personal",
                        "is_default": true,
                        "can_create_projects": true
                    },
                    {
                        "id": "org-team",
                        "name": "Product Team",
                        "is_default": false,
                        "can_create_projects": true
                    }
                ]}));
            }
            if request.path.contains("/projects/") && !request.path.contains("/projects/project-") {
                return Ok(serde_json::json!({"code": 0, "data": [
                    {
                        "id": "project-a",
                        "name": "Product Team Cloud",
                        "org_id": "org-team",
                        "updated_at": "2026-12-04T02:00:00Z"
                    },
                    {
                        "id": "project-personal",
                        "name": "Personal Cloud",
                        "org_id": "org-personal",
                        "updated_at": "2026-12-04T01:00:00Z"
                    }
                ]}));
            }
            if request.path.ends_with("/access/surfaces") {
                return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
            }
            if request.method == "PATCH" && request.path.ends_with("/visibility") {
                let vis = request
                    .body
                    .as_ref()
                    .and_then(|b| b["visibility"].as_str())
                    .unwrap_or("private")
                    .to_owned();
                patch_calls
                    .lock()
                    .unwrap()
                    .push((request.path.clone(), vis.clone()));
                let sid = request
                    .path
                    .trim_end_matches("/visibility")
                    .rsplit('/')
                    .next()
                    .unwrap_or("own-shared")
                    .to_owned();
                return Ok(serde_json::json!({
                    "id": sid,
                    "agent_id": "agent-a",
                    "title": "My Team Task",
                    "mode": "cloud_pi",
                    "visibility": vis,
                    "owner_user_id": "alice",
                    "owner_name": "Alice",
                    "updated_at": "2026-12-04T02:10:00Z"
                }));
            }
            if request.path.ends_with("/agents/sessions") {
                return Ok(serde_json::json!({"data": [
                    {
                        "id": "own-shared",
                        "agent_id": "agent-a",
                        "title": "My Team Task",
                        "mode": "cloud_pi",
                        "visibility": "project",
                        "owner_user_id": "alice",
                        "owner_name": "Alice",
                        "updated_at": "2026-12-04T02:03:00Z"
                    },
                    {
                        "id": "own-locked",
                        "agent_id": "agent-a",
                        "title": "My Private Draft",
                        "mode": "cloud_pi",
                        "visibility": "private",
                        "owner_user_id": "alice",
                        "owner_name": "Alice",
                        "updated_at": "2026-12-04T02:02:00Z"
                    },
                    {
                        "id": "teammate-task",
                        "agent_id": "agent-a",
                        "title": "Lin's Research",
                        "mode": "cloud_pi",
                        "visibility": "project",
                        "owner_user_id": "user-lin",
                        "owner_name": "Lin",
                        "updated_at": "2026-12-04T02:01:00Z"
                    }
                ]}));
            }
            base(request)
        }
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(
        &view,
        cx,
        "team and personal cloud machines loaded",
        &|s, cx| {
            let has_catalog = matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if entries.len() == 2
            );
            let has_machines = crate::features::cloud::global_machines_read(cx)
                .is_some_and(|m| m.organizations().len() >= 2);
            account::has_account(cx) && has_catalog && has_machines
        },
    );
    draw(cx);

    assert!(
        cx.debug_bounds("agent-sidebar-cloud-project-project-a")
            .is_none()
    );
    switch_organization_from_footer(cx, "account-organization-org-team");
    assert!(
        cx.debug_bounds("agent-sidebar-cloud-project-project-personal")
            .is_none()
    );

    // 1. Open Team Cloud Computer (`project-a`): composer shows Team visible | Only me toggle.
    let team_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("Team Cloud Computer listed");
    cx.simulate_mouse_move(team_row.center(), None, Modifiers::none());
    draw(cx);
    let team_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("Team Cloud `+` button");
    cx.simulate_click(team_plus.center(), Modifiers::none());
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.reconcile_cloud_sessions_for_test(
                "project-a",
                &[
                    po_client::cloud_access::chat_metadata::Session {
                        id: "own-shared".into(),
                        agent_id: "agent-a".into(),
                        title: Some("My Team Task".into()),
                        mode: "cloud_pi".into(),
                        visibility: Some("project".into()),
                        owner_user_id: Some("alice".into()),
                        owner_name: Some("Alice".into()),
                        updated_at: "2026-12-04T02:03:00Z".into(),
                    },
                    po_client::cloud_access::chat_metadata::Session {
                        id: "own-locked".into(),
                        agent_id: "agent-a".into(),
                        title: Some("My Private Draft".into()),
                        mode: "cloud_pi".into(),
                        visibility: Some("private".into()),
                        owner_user_id: Some("alice".into()),
                        owner_name: Some("Alice".into()),
                        updated_at: "2026-12-04T02:02:00Z".into(),
                    },
                    po_client::cloud_access::chat_metadata::Session {
                        id: "teammate-task".into(),
                        agent_id: "agent-a".into(),
                        title: Some("Lin's Research".into()),
                        mode: "cloud_pi".into(),
                        visibility: Some("project".into()),
                        owner_user_id: Some("user-lin".into()),
                        owner_name: Some("Lin".into()),
                        updated_at: "2026-12-04T02:01:00Z".into(),
                    },
                ],
                cx,
            );
        });
    });
    settle_cloud(
        &view,
        cx,
        "Team Cloud tasks reconciled",
        &|s, cx| {
            let rows = s
                .agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::cloud("project-a")));
            rows.len() == 3 && s.agent.launcher.read(cx).is_team_cloud_project("project-a", cx)
        },
    );
    draw(cx);

    assert!(
        cx.debug_bounds("launcher-cloud-team-toggle").is_none(),
        "Decision D: cloud computer composer does not render retired team visibility toggle"
    );
    assert!(
        cx.debug_bounds("launcher-cloud-team-visible").is_none(),
        "Decision D: Team visible toggle must be hidden"
    );
    assert!(
        cx.debug_bounds("launcher-cloud-only-me").is_none(),
        "Decision D: Only me toggle must be hidden"
    );
    assert!(
        cx.debug_bounds("hosted-task-takeover").is_none(),
        "Decision D: cloud computer chats must not render takeover button"
    );

    // 2. Right-click own task card -> neither "Lock, only me" nor "Share with team" appears.
    let shared_card_bounds = cx
        .debug_bounds("agent-sidebar-row-0")
        .expect("own-shared row rendered");
    cx.simulate_mouse_down(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(shared_card_bounds.center(), MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-card-lock").is_none(),
        "Decision D: sidebar context menu must not offer Lock"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-card-unlock").is_none(),
        "Decision D: sidebar context menu must not offer Share with team"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-unlock-dialog").is_none(),
        "Decision D: unlock confirmation dialog must never open"
    );
    assert!(patch_calls.lock().unwrap().is_empty());

    switch_organization_from_footer(cx, "account-organization-org-personal");
    assert!(
        cx.debug_bounds("agent-sidebar-cloud-project-project-a")
            .is_none()
    );
    view.read_with(cx, |s, cx| {
        let sessions = s.agent.sessions.read(cx);
        assert!(!sessions.machine_visible(&Machine::cloud("project-a")));
        assert!(
            sessions
                .listed_rows(&Place::loose(Machine::cloud("project-a")))
                .is_empty()
        );
        assert!(sessions.active_machine().is_local());
    });
    switch_organization_from_footer(cx, "account-organization-org-team");
    view.read_with(cx, |s, cx| {
        let sessions = s.agent.sessions.read(cx);
        assert_eq!(
            sessions
                .listed_rows(&Place::loose(Machine::cloud("project-a")))
                .len(),
            3
        );
    });
    switch_organization_from_footer(cx, "account-organization-org-personal");
    // 3. Switch to Personal Cloud Computer (`project-personal`): also no visibility toggle.
    let personal_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-personal")
        .expect("Personal Cloud Computer listed");
    cx.simulate_mouse_move(personal_row.center(), None, Modifiers::none());
    draw(cx);
    let personal_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-personal")
        .expect("Personal Cloud `+` button");
    cx.simulate_click(personal_plus.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-cloud-team-toggle").is_none(),
        "Personal Cloud Computer hides visibility toggle"
    );
}

#[gpui::test]
fn agent_sidebar_renders_vertical_guides_and_animates_disclosure_like_ide_view(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let sidebar = view.read_with(cx, |s, _| s.agent.sidebar.clone());
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    // 0. Before any sessions exist, an expanded empty computer still renders
    //    its vertical guide and quiet Empty placeholder, and folds cleanly.
    cx.run_until_parked();
    draw(cx);
    let empty_heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("empty This Mac heading");
    let empty_placeholder = cx
        .debug_bounds("agent-sidebar-machine-empty-local")
        .expect("empty expanded computer shows Empty placeholder");
    assert!(
        cx.debug_bounds("agent-sidebar-guide-local").is_some(),
        "empty expanded computer still shows vertical guide beside Empty placeholder"
    );
    assert!(empty_placeholder.top() >= empty_heading.bottom());

    let work = sessions.update(cx, |s, cx| {
        let work = s.add_space_for_test("Work");
        s.add_saved_session_for_test("Weekly report", None);
        s.add_saved_session_for_test("Fix login", None);
        cx.notify();
        work
    });
    let first_card = sessions
        .read_with(cx, |s, _| s.card_for_test("Weekly report"))
        .unwrap();
    sessions.update(cx, |s, cx| {
        s.move_for_test(&first_card, Some(work.clone()), cx);
    });
    cx.run_until_parked();
    draw(cx);

    // 1. Hydration does not animate; expanded computer and Space each paint a
    //    1px vertical tree guide aligned like IDE View's Explorer.
    sidebar.read_with(cx, |s, _| {
        assert!(!s.motion().is_running(), "initial hydration must not animate");
    });
    let heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading");
    let machine_guide = cx
        .debug_bounds("agent-sidebar-guide-local")
        .expect("expanded computer renders a vertical guide line");
    let space_guide_selector =
        Box::leak(format!("agent-sidebar-space-guide-{work}").into_boxed_str());
    let space_guide = cx
        .debug_bounds(space_guide_selector)
        .expect("expanded Space renders a nested vertical guide line");
    assert!(
        (f32::from(machine_guide.size.width) - 1.).abs() < 0.01,
        "computer guide is a 1px vertical line: {machine_guide:?}"
    );
    assert!(
        (f32::from(space_guide.size.width) - 1.).abs() < 0.01,
        "Space guide is a 1px vertical line: {space_guide:?}"
    );
    assert!(
        machine_guide.top() >= heading.bottom(),
        "computer guide starts beneath its heading"
    );
    assert!(
        space_guide.left() > machine_guide.left(),
        "nested Space guide sits indented inside its computer's guide"
    );

    // 2. Folding This Mac via its chevron starts a smooth closing disclosure
    //    while removing live selectors immediately (retracting rows are inert ghosts).
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("This Mac disclosure chevron");
    let started = std::time::Instant::now();
    cx.simulate_click(local_chevron.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "closing ghosts do not expose live row selectors"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-guide-local").is_none(),
        "closing ghosts do not expose live guide selectors"
    );
    let folded_heading = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("folded machine heading");
    let folded_count = cx
        .debug_bounds("agent-sidebar-machine-count-local")
        .expect("folded machine shows its conversation count inline beside the name");
    let folded_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .expect("folded machine exposes its disclosure toggle in the computer logo slot");
    assert!(
        folded_chevron.right() <= folded_count.left(),
        "disclosure toggle sits in the leading computer logo slot before the name and count ({folded_chevron:?} vs {folded_count:?})"
    );
    assert!(
        folded_count.right() < folded_heading.right() - px(40.),
        "conversation count stays tucked next to the machine name instead of the far right edge ({folded_count:?} inside {folded_heading:?})"
    );
    if started.elapsed() < std::time::Duration::from_millis(180) {
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure("machine:local").is_some(),
                "folding a computer starts the 220ms trapezoid disclosure"
            );
        });
    }

    // 3. Expanding This Mac via its chevron animates back open and restores the vertical guide.
    let started = std::time::Instant::now();
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .unwrap();
    cx.simulate_click(local_chevron.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_some());
    if started.elapsed() < std::time::Duration::from_millis(180) {
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure("machine:local").is_some(),
                "expanding a computer animates smoothly"
            );
        });
    }

    // 4. Folding a Space animates its nested disclosure.
    let space_heading_selector =
        Box::leak(format!("agent-sidebar-heading-{work}").into_boxed_str());
    let space_heading = cx
        .debug_bounds(space_heading_selector)
        .expect("Space heading");
    let started = std::time::Instant::now();
    cx.simulate_click(space_heading.center(), Modifiers::none());
    draw(cx);
    if started.elapsed() < std::time::Duration::from_millis(180) {
        let space_key = format!("space:{work}");
        sidebar.read_with(cx, |s, _| {
            assert!(
                s.motion().disclosure(&space_key).is_some(),
                "folding a Space animates its nested disclosure"
            );
        });
    }

    // Closing rows retain their guides while clipped. Settle the transition
    // before checking the folded tree.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    assert!(cx.debug_bounds(space_guide_selector).is_none());

    // 5. Reduced motion lands immediately without running a timeline.
    let local_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-local")
        .unwrap();
    cx.simulate_click(local_chevron.center(), Modifiers::none());
    draw(cx);
    sidebar.read_with(cx, |s, _| {
        assert_eq!(s.motion().disclosure("machine:local"), None);
        assert!(!s.motion().is_running());
    });
}

#[gpui::test]
fn new_chat_row_lives_at_top_of_sidebar_and_targets_selected_machine(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::SessionSummary;
    use crate::app::sessions::{Machine, Place};
    use crate::features::cloud::agent_compute::{
        global_computer_agents, testing as computer_testing,
    };
    use crate::features::cloud::{CatalogState, account};

    let base = with_catalog(cloud_project_responder());
    let responder: po_client::cloud_access::account::Responder =
        std::sync::Arc::new(move |request| base(request));
    let comp = computer_testing::computer(true, &[]);
    comp.host.seed_session(
        SessionSummary {
            id: "cloud-team-1".into(),
            title: Some("Cloud Standup".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-03T02:00:00Z".into(),
            ..SessionSummary::default()
        },
        Vec::new(),
    );

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        let store = global_computer_agents(cx);
        computer_testing::install(&store, &comp, cx);
    });
    cx.simulate_resize(size(px(1200.), px(760.)));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let sidebar_bounds = cx
        .debug_bounds("agent-sidebar")
        .expect("left Agent sidebar painted");
    let new_chat_bounds = cx
        .debug_bounds("agent-sidebar-new-thread")
        .expect("New chat first row painted in left Agent sidebar");
    let machine_bounds = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading painted below New chat");

    // 1. Traffic-light strip stays clean: New chat lives inside the sidebar list,
    // aligned to the machine column, right above This Mac, with no search row.
    assert!(
        new_chat_bounds.top() >= sidebar_bounds.top(),
        "New chat sits inside the sidebar list below the traffic-light strip ({new_chat_bounds:?} vs {sidebar_bounds:?})"
    );
    assert!(
        new_chat_bounds.bottom() < machine_bounds.top(),
        "New chat sits directly above This Mac ({new_chat_bounds:?} vs {machine_bounds:?})"
    );
    assert!(
        (new_chat_bounds.left() - machine_bounds.left()).abs() <= px(0.5)
            && (new_chat_bounds.right() - machine_bounds.right()).abs() <= px(0.5),
        "New chat aligns horizontally with computer rows ({new_chat_bounds:?} vs {machine_bounds:?})"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-search").is_none(),
        "no permanent search row is painted by default"
    );

    // 2. Clicking New chat with a Local card selected targets This Mac.
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::Local);
    });
    cx.simulate_click(new_chat_bounds.center(), Modifiers::none());
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::Local);
    });

    // 3. Open a Cloud machine card, then click New chat: opens on that Cloud machine.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a listed in ADE sidebar");
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_plus = cx
        .debug_bounds("agent-sidebar-cloud-new-project-a")
        .expect("project-a `+` action");
    cx.simulate_click(cloud_plus.center(), Modifiers::none());
    settle_cloud(&view, cx, "project-a live and synced", &|s, cx| {
        s.agent.launcher.read(cx).is_cloud_live("project-a")
            && !s
                .agent
                .sessions
                .read(cx)
                .listed_rows(&Place::loose(Machine::cloud("project-a")))
                .is_empty()
    });
    let cloud_card_id = sessions.read_with(cx, |s, _| {
        s.listed_rows(&Place::loose(Machine::cloud("project-a")))[0]
            .id
            .clone()
    });
    cx.update(|window, cx| {
        sessions.update(cx, |s, cx| s.show_card(&cloud_card_id, None, window, cx));
    });
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(s.active_machine(), Machine::cloud("project-a"));
    });

    draw(cx);
    let new_chat_bounds = cx.debug_bounds("agent-sidebar-new-thread").unwrap();
    cx.simulate_click(new_chat_bounds.center(), Modifiers::none());
    cx.run_until_parked();
    sessions.read_with(cx, |s, _| {
        assert_eq!(
            s.active_machine(),
            Machine::cloud("project-a"),
            "New chat opens on the selected card's Cloud machine"
        );
    });
}

/// Multi-session left-sidebar cards default to Scheme D (color-coded split
/// minimap, `ade-card-marks/v1.html`) and switch live to Scheme A (active
/// Agent glyph + corner split badge) via Settings → Experimental Features →
/// Left Sidebar Features, reflecting horizontal and vertical split layouts accurately.
#[gpui::test]
fn left_sidebar_multi_session_card_marks_follow_experimental_feature_flag(
    cx: &mut TestAppContext,
) {
    use crate::features::agent_bench::{AgentBenchEvent, Edge};
    use crate::features::settings::{LeftSidebarCardMark, Page};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let (solo, team, partner) = sessions.update(cx, |s, cx| {
        let solo = s.add_saved_session_for_test("Solo thread", None);
        let partner = s.add_saved_session_for_test("Partner thread", None);
        let team = s.add_saved_session_for_test("Team thread", None);
        cx.notify();
        (solo, team, partner)
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&team, w, cx));
    cx.run_until_parked();
    draw(cx);

    // Combine `partner` onto the right edge of `team` -> Horizontal split.
    let team_tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&team))[0];
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: partner.clone(),
            target: team_tab,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    draw(cx);

    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let session_ids: Vec<String> = sessions.read_with(cx, |s, _| {
        s.library()
            .card(&team)
            .unwrap()
            .sessions
            .iter()
            .map(|c| c.id.clone())
            .collect()
    });
    assert_eq!(session_ids.len(), 2);

    // 1. Default flag is Scheme D (Minimap): solo card untouched, team card
    //    renders split minimap with left/right panes laid out side by side.
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_card_mark,
            LeftSidebarCardMark::Minimap
        );
    });
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-card-mark-minimap-{solo}")))
            .is_none(),
        "single-session card stays unchanged"
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-card-mark-badge-{solo}")))
            .is_none()
    );
    let minimap_bounds = cx
        .debug_bounds(leak(format!("agent-sidebar-card-mark-minimap-{team}")))
        .expect("Scheme D split minimap rendered by default");
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-card-mark-badge-{team}")))
            .is_none()
    );
    let left_pane = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-minimap-pane-{}",
            session_ids[0]
        )))
        .expect("left pane cell painted in Scheme D minimap");
    let right_pane = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-minimap-pane-{}",
            session_ids[1]
        )))
        .expect("right pane cell painted in Scheme D minimap");
    assert!(
        left_pane.size.width > px(2.)
            && right_pane.size.width > px(2.)
            && left_pane.size.height > px(6.)
            && left_pane.right() < right_pane.left(),
        "Horizontal split renders two side-by-side minimap cells: {left_pane:?} vs {right_pane:?} in {minimap_bounds:?}"
    );

    // 2. Rearrange into a Vertical split -> minimap cells flip to top/bottom.
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&team));
    workbench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::PaneDropped {
            tab: tabs[1],
            target: tabs[0],
            edge: Edge::Bottom,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let top_pane = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-minimap-pane-{}",
            session_ids[0]
        )))
        .expect("top minimap cell painted");
    let bottom_pane = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-minimap-pane-{}",
            session_ids[1]
        )))
        .expect("bottom minimap cell painted");
    assert!(
        top_pane.size.width > px(8.)
            && top_pane.size.height > px(2.)
            && bottom_pane.size.height > px(2.)
            && top_pane.bottom() < bottom_pane.top(),
        "Vertical split renders two stacked minimap cells: {top_pane:?} vs {bottom_pane:?}"
    );

    // 3. Switch via Settings → Appearance → ADE sidebar to Scheme A (Badge).
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    let badge_seg = sidebar_setting(cx, "experimental-left-sidebar-card-mark-badge");
    cx.simulate_click(badge_seg.center(), Modifiers::none());
    cx.run_until_parked();
    super::appearance_settings::click_appearance(cx, "appearance-done");
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_card_mark,
            LeftSidebarCardMark::Badge
        );
    });
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-card-mark-minimap-{team}")))
            .is_none(),
        "Scheme D minimap hidden when Badge flag is active"
    );
    let badge_bounds = cx
        .debug_bounds(leak(format!("agent-sidebar-card-mark-badge-{team}")))
        .expect("Scheme A corner split badge rendered");
    let badge_top = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-badge-pane-{}",
            session_ids[0]
        )))
        .expect("top badge pane painted");
    let badge_bottom = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-card-mark-badge-pane-{}",
            session_ids[1]
        )))
        .expect("bottom badge pane painted");
    assert!(
        badge_top.size.width > px(8.)
            && badge_top.size.height > px(2.)
            && badge_bottom.size.height > px(2.)
            && badge_top.bottom() < badge_bottom.top(),
        "Scheme A badge reflects vertical split: {badge_top:?} vs {badge_bottom:?} in {badge_bounds:?}"
    );
    assert!(
        session_ids.iter().any(|sid| {
            cx.debug_bounds(leak(format!("agent-sidebar-card-mark-badge-on-{sid}")))
                .is_some()
        }),
        "focused pane in Scheme A badge is highlighted"
    );

    // 4. Switch back to Scheme D (Minimap) via Settings → Experimental Features.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    let minimap_seg = sidebar_setting(cx, "experimental-left-sidebar-card-mark-minimap");
    cx.simulate_click(minimap_seg.center(), Modifiers::none());
    cx.run_until_parked();
    super::appearance_settings::click_appearance(cx, "appearance-done");
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_card_mark,
            LeftSidebarCardMark::Minimap
        );
    });
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-card-mark-minimap-{team}")))
            .is_some(),
        "Scheme D split minimap restored live"
    );
}

/// ADE View's "New cloud machine…" opens its own dedicated computer-claiming
/// sheet (`ade-new-machine/v1.html`, completely separate from IDE's
/// `CreateProject`): auto-picks the next unused Hall-of-Fame computer, updates
/// the hero/name on shape click, allows inviting selected teammates, and
/// boots a unified Cloud Computer without a separate desktop patch. It saves
/// `ComputerIdentity` and connects live.
#[gpui::test]
fn ade_new_cloud_machine_carousel_preserves_identity_access_and_boots_in_current_workspace(
    cx: &mut TestAppContext,
) {
    new_machine_creation(cx, false);
}

#[gpui::test]
fn ade_new_cloud_machine_keeps_the_form_on_project_limit_and_does_not_replay_blocked_invites(
    cx: &mut TestAppContext,
) {
    new_machine_creation(cx, true);
}

fn switch_organization_from_footer(cx: &mut VisualTestContext, row: &'static str) {
    let trigger = cx
        .debug_bounds("agent-sidebar-account")
        .expect("account menu");
    cx.simulate_click(trigger.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    draw(cx);
    let switch = cx
        .debug_bounds("ade-workspace-switcher")
        .expect("current workspace");
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    draw(cx);
    let choice = cx
        .debug_bounds(row)
        .expect("organization in workspace flyout");
    assert!(cx.debug_bounds("account-new-organization").is_some());
    cx.simulate_click(choice.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

fn new_machine_creation(cx: &mut TestAppContext, denials: bool) {
    use crate::features::cloud::{CatalogState, account};
    use crate::ui::components::ComputerShape;
    use std::sync::{Arc, Mutex};

    let created_req: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
    let sandbox_req: Arc<Mutex<Option<(String, serde_json::Value)>>> = Arc::new(Mutex::new(None));
    let visibility_req: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let added_members: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let created_req_r = created_req.clone();
    let sandbox_req_r = sandbox_req.clone();
    let visibility_req_r = visibility_req.clone();
    let added_members_r = added_members.clone();
    let creation_keys = Arc::new(Mutex::new(Vec::new()));
    let keys = creation_keys.clone();

    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        let path = request.path.as_str();
        let method = request.method.as_str();
        if path.ends_with("/organizations/") || path.ends_with("/organizations") {
            return Ok(serde_json::json!({
                "code": 0,
                "data": [
                    {
                        "id": "org-personal",
                        "name": "Personal",
                        "is_default": true,
                        "can_create_projects": true,
                        "can_manage_space": true
                    },
                    {
                        "id": "org-acme",
                        "name": "Acme Studio",
                        "is_default": false,
                        "can_create_projects": true,
                        "can_manage_space": true,
                        "livery_family": "camo",
                        "livery_seed": 445
                    }
                ]
            }));
        }
        if path.ends_with("/organizations/org-acme/members") {
            return Ok(serde_json::json!({
                "code": 0,
                "data": [
                    {"user_id": "u-1", "display_name": "Lin", "role": "owner"},
                    {"user_id": "u-2", "display_name": "Tom", "role": "member"}
                ]
            }));
        }
        if method == "POST" && (path.ends_with("/projects/") || path.ends_with("/projects")) {
            let body = request.body.clone().unwrap_or_default();
            let name = body["name"].as_str().unwrap_or("Lamp").to_owned();
            let org = body["org_id"].as_str().unwrap_or("").to_owned();
            let mut keys = keys.lock().unwrap();
            keys.push(request.idempotency_key.clone().expect("creation key"));
            if denials && keys.len() == 1 {
                return Err(po_client::cloud_access::account::Error::Response(
                    403,
                    Some(po_client::cloud_access::account::PROJECT_LIMIT_EXCEEDED),
                    Default::default(),
                ));
            }
            *created_req_r.lock().unwrap() = Some((name.clone(), org));
            return Ok(serde_json::json!({
                "code": 0,
                "data": {"id": "project-lamp", "name": name}
            }));
        }
        if method == "PUT" && path.ends_with("/projects/project-lamp") {
            let body = request.body.clone().unwrap_or_default();
            if let Some(vis) = body["visibility"].as_str() {
                *visibility_req_r.lock().unwrap() = Some(vis.to_owned());
            }
            return Ok(serde_json::json!({
                "code": 0,
                "data": {"id": "project-lamp", "name": "Lamp", "visibility": "private"}
            }));
        }
        if method == "POST" && path.ends_with("/projects/project-lamp/members") {
            let body = request.body.clone().unwrap_or_default();
            if let (Some(uid), Some(role)) = (body["user_id"].as_str(), body["role"].as_str()) {
                added_members_r
                    .lock()
                    .unwrap()
                    .push((uid.to_owned(), role.to_owned()));
            }
            if denials {
                return Err(po_client::cloud_access::account::Error::Response(
                    409,
                    Some("seat_purchase_required"),
                    Default::default(),
                ));
            }
            return Ok(serde_json::json!({"code": 0, "data": null}));
        }
        if method == "PUT" && path.ends_with("/projects/project-lamp/workbench/sandbox") {
            let body = request.body.clone().unwrap_or_default();
            *sandbox_req_r.lock().unwrap() = Some(("project-lamp".into(), body.clone()));
            return Ok(serde_json::json!({
                "code": 0,
                "data": {"desktop": true}
            }));
        }
        if method == "GET" && (path.ends_with("/projects/") || path.ends_with("/projects")) {
            let mut list = vec![
                serde_json::json!({"id": "project-bondi", "name": "Bondi", "org_id": "org-personal", "updated_at": "2026-10-02T00:00:00Z"}),
                serde_json::json!({"id": "project-cube", "name": "Cube", "org_id": "org-personal", "updated_at": "2026-10-01T00:00:00Z"}),
            ];
            if let Some((name, org)) = created_req_r.lock().unwrap().clone() {
                list.insert(
                    0,
                    serde_json::json!({"id": "project-lamp", "name": name, "org_id": org, "updated_at": "2026-10-03T00:00:00Z"}),
                );
            }
            return Ok(serde_json::json!({"code": 0, "data": list}));
        }
        if path.ends_with("/repository-context") {
            let pid = if path.contains("project-lamp") {
                "project-lamp"
            } else {
                "project-bondi"
            };
            return Ok(serde_json::json!({"code": 0, "data": {
                "target": {"kind": "project_root", "project_id": pid},
                "project": {"id": pid, "name": "Lamp", "capabilities": ["content.read", "content.write"]},
                "scope_path": null
            }}));
        }
        if path.ends_with("/workbench/files") {
            return Ok(serde_json::json!({"entries": []}));
        }
        if path.ends_with("/workbench") {
            let pid = if path.contains("project-lamp") {
                "project-lamp"
            } else {
                "project-bondi"
            };
            return Ok(serde_json::json!({"workspace": {
                "id": "workspace-lamp",
                "project_id": pid,
                "generation": "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859",
                "state": "running",
                "target_ref": "refs/heads/main"
            }}));
        }
        Ok(serde_json::json!({}))
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(900.)));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    // Exercise the shipped defaults through creation and boot, not a forced opt-in.
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog and spaces ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if entries.len() == 2
            )
            && crate::features::cloud::global_machines_read(cx)
                .is_some_and(|m| m.organizations().len() == 2)
    });
    draw(cx);

    // Acme has no computers yet. Choose it once, before opening the form.
    switch_organization_from_footer(cx, "account-organization-org-acme");
    assert!(
        cx.debug_bounds("agent-sidebar-cloud-project-project-bondi")
            .is_none()
    );
    // 1. Click "New cloud machine…" in the ADE place menu.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let add_cloud = cx
        .debug_bounds("place-cloud-add-folder")
        .expect("New cloud machine… item in ADE place menu");
    cx.simulate_click(add_cloud.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // Opens ADE's own NewCloudMachine dialog, NEVER IDE's CreateProject.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
        assert!(
            s.home.read(cx).create.is_none(),
            "ADE new machine must not touch IDE Home CreateProject"
        );
    });
    assert!(cx.debug_bounds("ade-new-cloud-machine").is_some());
    assert!(
        cx.debug_bounds("ade-new-machine-hero-livery").is_none(),
        "New cloud machine dialog never shows a banner/livery strip"
    );
    assert!(cx.debug_bounds("ade-new-machine-carousel").is_some());
    assert!(cx.debug_bounds("ade-new-machine-collaborators").is_none());
    assert!(cx.debug_bounds("ade-new-machine-access").is_some());
    assert!(cx.debug_bounds("ade-new-machine-guest-0").is_none());
    for color in [
        "ade-new-machine-color-0",
        "ade-new-machine-color-1",
        "ade-new-machine-color-2",
        "ade-new-machine-color-3",
        "ade-new-machine-color-4",
        "ade-new-machine-color-5",
        "ade-new-machine-color-6",
        "ade-new-machine-color-7",
    ] {
        assert!(cx.debug_bounds(color).is_some());
    }

    // 1b. Clicking the computer name edits in place with zero layout/position shift.
    let name_before = cx
        .debug_bounds("ade-new-machine-name")
        .expect("inline editable computer name");
    let model_before = cx
        .debug_bounds("ade-new-machine-real-model")
        .expect("real model subtitle");
    cx.simulate_click(name_before.center(), Modifiers::none());
    draw(cx);
    let name_editing = cx
        .debug_bounds("ade-new-machine-name")
        .expect("same inline name element stays mounted while editing");
    let model_editing = cx
        .debug_bounds("ade-new-machine-real-model")
        .expect("real model subtitle while editing");
    assert!(
        (name_before.origin.x - name_editing.origin.x).abs() < px(0.5)
            && (name_before.origin.y - name_editing.origin.y).abs() < px(0.5)
            && (name_before.size.width - name_editing.size.width).abs() < px(0.5)
            && (name_before.size.height - name_editing.size.height).abs() < px(0.5)
            && (model_before.origin.y - model_editing.origin.y).abs() < px(0.5),
        "clicking computer name must not shift layout ({name_before:?} vs {name_editing:?}, model {model_before:?} vs {model_editing:?})"
    );
    let caret = view.read_with(cx, |s, cx| {
        s.agent
            .new_machine
            .read(cx)
            .name_cursor_bounds(cx)
            .expect("focused inline name caret bounds")
    });
    assert!(
        (caret.center().x - name_editing.center().x).abs() < px(36.),
        "inline computer name text and caret must stay centered inside the field (caret={caret:?}, field={name_editing:?})"
    );
    // Clicking the subtitle finishes editing cleanly without shifting layout.
    cx.simulate_click(model_editing.center(), Modifiers::none());
    draw(cx);
    let name_after = cx.debug_bounds("ade-new-machine-name").unwrap();
    assert!(
        (name_before.origin.y - name_after.origin.y).abs() < px(0.5)
            && (name_before.size.height - name_after.size.height).abs() < px(0.5),
        "blurring inline rename keeps identical geometry"
    );

    // The carousel covers the whole catalog, wraps, and allows direct
    // selection of a neighbor. All choices preserve the draft.
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let button = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(button.center(), Modifiers::none());
        draw(cx);
    };
    let current = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            s.agent.new_machine.read(cx).draft_identity(cx).unwrap().0
        })
    };
    click(cx, "ade-new-machine-name");
    cx.simulate_input("N");
    draw(cx);
    let draft_name = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            s.agent.new_machine.read(cx).draft_identity(cx).unwrap().1
        })
    };
    let name = draft_name(cx);
    assert!(name.contains('N'));
    click(cx, "ade-new-machine-real-model");
    let first = current(cx);
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_ne!(current(cx), first);
    cx.simulate_keystrokes("left");
    draw(cx);
    assert_eq!(current(cx), first);
    let mut seen = std::collections::HashSet::new();
    for _ in ComputerShape::CLOUD_PICKER_ORDER {
        assert!(seen.insert(current(cx)));
        click(cx, "ade-new-machine-next");
    }
    assert_eq!(first, current(cx));
    click(cx, "ade-new-machine-prev");
    click(cx, "ade-new-machine-right-preview");
    assert_eq!(first, current(cx));
    for _ in ComputerShape::CLOUD_PICKER_ORDER {
        if current(cx) == ComputerShape::IMacG4 {
            break;
        }
        click(cx, "ade-new-machine-next");
    }
    click(cx, "ade-new-machine-color-2");

    // 3. A read-only destination label replaces the per-creation picker.
    assert!(
        cx.debug_bounds("ade-current-organization-org-acme")
            .is_some()
    );
    assert!(cx.debug_bounds("ade-organization-org-acme").is_none());
    assert!(cx.debug_bounds("ade-organization-org-personal").is_none());
    click(cx, "ade-new-machine-access");
    assert!(cx.debug_bounds("ade-new-machine-submit").is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while cx.debug_bounds("ade-new-machine-member-0").is_none() {
        assert!(std::time::Instant::now() < deadline, "missing Acme members");
        std::thread::sleep(std::time::Duration::from_millis(1));
        cx.run_until_parked();
        draw(cx);
    }
    assert!(
        cx.debug_bounds("ade-new-machine-hero-livery").is_none(),
        "selecting a team keeps the dialog clean with no banner strip"
    );

    // 4. Only the optional access page shows invitations.
    assert!(
        cx.debug_bounds("ade-new-machine-screen-switch").is_none(),
        "unified Cloud Computers omit the legacy With a screen switch"
    );
    assert!(
        cx.debug_bounds("ade-new-machine-collaborators").is_some(),
        "the access button opens the collaborator picker"
    );
    let first_member = cx
        .debug_bounds("ade-new-machine-member-0")
        .expect("teammate pill visible in collaborator picker");
    cx.simulate_click(first_member.center(), Modifiers::none());
    draw(cx);

    click(cx, "ade-new-machine-access-done");
    assert!(cx.debug_bounds("ade-new-machine-collaborators").is_none());
    assert!(cx.debug_bounds("ade-new-machine-guest-0").is_some());
    assert_eq!(current(cx), ComputerShape::IMacG4);
    assert_eq!(draft_name(cx), name);
    // 5. Creation in org-acme is private, invites
    //    only the selected collaborator, persists ComputerIdentity, connects
    //    to Live, and auto-closes cleanly.
    let submit = cx
        .debug_bounds("ade-new-machine-submit")
        .expect("Create computer button");
    cx.simulate_click(submit.center(), Modifiers::none());
    if denials {
        for selector in ["ade-new-machine-submit", "ade-new-machine-retry"] {
            settle_cloud(&view, cx, selector, &|s, cx| {
                s.top_dialog(cx).as_deref() == Some("Billing")
            });
            view.read_with(cx, |s, cx| {
                assert!(s.has_dialog("NewCloudMachine", cx));
                assert!(!s.agent.launcher.read(cx).is_cloud_live("project-lamp"));
            });
            view.update_in(cx, |s, w, cx| {
                s.dialogs.update(cx, |d, cx| d.dismiss_top(w, cx))
            });
            cx.run_until_parked();
            draw(cx);
            let retry = cx.debug_bounds(selector).expect("original task stays open");
            cx.simulate_click(retry.center(), Modifiers::none());
        }
        let keys = creation_keys.lock().unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
    }
    settle_cloud(&view, cx, "new cloud machine created and connected live", &|s, cx| {
        s.agent.launcher.read(cx).is_cloud_live("project-lamp")
            && s.top_dialog(cx).is_none()
    });
    draw(cx);

    assert_eq!(
        created_req.lock().unwrap().as_ref().map(|(_, org)| org.as_str()),
        Some("org-acme"),
        "project created inside the chosen team space"
    );
    assert_eq!(
        visibility_req.lock().unwrap().as_deref(),
        Some("private"),
        "Team computer sets visibility=private instead of exposing to the whole org"
    );
    assert_eq!(
        added_members.lock().unwrap().as_slice(),
        &[("u-1".to_owned(), "editor".to_owned())],
        "only the selected teammate was invited to the new computer"
    );
    assert!(
        sandbox_req.lock().unwrap().is_none(),
        "unified Cloud Computer creation needs no separate desktop=true patch"
    );
    view.read_with(cx, |s, cx| {
        let identities = s
            .agent
            .sessions
            .read(cx)
            .library()
            .resolve_computer_identities(&["project-lamp"]);
        let lamp = identities.get("project-lamp").expect("identity stored");
        assert_eq!(lamp.shape, ComputerShape::IMacG4);
        assert_eq!(lamp.color, crate::ui::components::COMPUTER_COLORS[2]);
        assert!(lamp.name.as_deref().is_some_and(|n| !n.is_empty()));
        assert_eq!(
            s.agent.launcher.read(cx).effective_cloud_project().as_deref(),
            Some("project-lamp"),
            "composer place tray switched to the new cloud machine"
        );
    });
}

#[gpui::test]
fn ade_composer_banner_shows_computer_color_and_updates_from_computer_settings(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};
    use crate::features::settings::Page;
    use crate::ui::components::ComputerBanner;
    use po_client::cloud_access::livery::{LiveryFamily, reroll_livery_seed};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.cloud_computer_screen = true;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    // 1. Default This Mac blank composer keeps a neutral gray banner tray.
    let neutral_banner_height = cx
        .debug_bounds("launcher-place")
        .expect("neutral banner tray")
        .size
        .height;
    assert!(
        cx.debug_bounds("launcher-place-livery").is_none(),
        "uncustomized This Mac stays neutral gray"
    );

    // 2. Switching to Cloud Computer `project-a` immediately renders its own
    //    per-computer default livery banner on the click frame.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let cloud_row = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("project-a in place menu");
    cx.simulate_click(cloud_row.center(), Modifiers::none());
    draw(cx);

    assert!(
        cx.debug_bounds("launcher-place-livery").is_some(),
        "switching to a Cloud Computer immediately renders its per-computer livery banner"
    );
    let livery_banner_height = cx
        .debug_bounds("launcher-place")
        .expect("livery banner tray")
        .size
        .height;
    assert!(
        (livery_banner_height - neutral_banner_height).abs() < px(0.5),
        "Livery and Neutral composer banners must have identical height ({livery_banner_height:?} vs {neutral_banner_height:?})"
    );
    settle_cloud(&view, cx, "project-a hosted and live", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).is_cloud_live("project-a")
    });
    draw(cx);

    // 3. Open Right Sidebar inline Computer Settings (`... -> Settings`):
    //    overview stays calm with a single `Appearance ›` row; clicking it pushes
    //    into the dedicated Appearance subview with all 6 liveries + Reroll + Neutral.
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    let more_bounds = cx
        .debug_bounds("inspector-computer-more")
        .expect("Computer actions button");
    cx.simulate_click(more_bounds.center(), Modifiers::none());
    draw(cx);
    let settings_item = cx
        .debug_bounds("inspector-menu-settings")
        .expect("Settings menu item");
    cx.simulate_click(settings_item.center(), Modifiers::none());
    draw(cx);

    assert!(
        cx.debug_bounds("inspector-banner-preview").is_none(),
        "Settings overview hides styling pickers behind the single Appearance row"
    );
    let appearance_row = cx
        .debug_bounds("inspector-settings-appearance")
        .expect("Appearance summary row in Settings overview");
    cx.simulate_click(appearance_row.center(), Modifiers::none());
    draw(cx);

    assert!(cx.debug_bounds("inspector-computer-appearance").is_some());
    assert!(cx.debug_bounds("inspector-banner-preview").is_some());
    for sel in [
        "inspector-banner-color-none",
        "inspector-banner-livery-camo",
        "inspector-banner-livery-stars",
        "inspector-banner-livery-tartan",
        "inspector-banner-livery-topo",
        "inspector-banner-livery-crackle",
        "inspector-banner-livery-signal",
    ] {
        assert!(
            cx.debug_bounds(sel).is_some(),
            "Neutral and all 6 livery families appear together in the Appearance subview ({sel})"
        );
    }
    let neutral_tile = cx.debug_bounds("inspector-banner-color-none").unwrap();
    let camo_tile = cx.debug_bounds("inspector-banner-livery-camo").unwrap();
    assert!(
        (neutral_tile.size.width - camo_tile.size.width).abs() <= px(1.)
            && (neutral_tile.size.height - camo_tile.size.height).abs() < px(0.5)
            && (neutral_tile.origin.y - camo_tile.origin.y).abs() < px(0.5),
        "Neutral tile and livery tiles must have identical size in the same grid ({neutral_tile:?} vs {camo_tile:?})"
    );

    // Pick Stars livery, then Reroll its seed.
    let stars_card = cx
        .debug_bounds("inspector-banner-livery-stars")
        .expect("Stars livery tile");
    cx.simulate_click(stars_card.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    let initial_stars_seed = view.read_with(cx, |s, cx| {
        let saved = s
            .agent
            .sessions
            .read(cx)
            .library()
            .computer_identities
            .get("project-a")
            .cloned()
            .expect("project-a identity persisted");
        match saved.banner {
            Some(ComputerBanner::Livery {
                family: LiveryFamily::Stars,
                seed,
            }) => seed,
            other => panic!("expected Stars livery, got {other:?}"),
        }
    });
    assert!(cx.debug_bounds("launcher-place-livery").is_some());

    let reroll_btn = cx
        .debug_bounds("inspector-banner-livery-reroll")
        .expect("Reroll button appears when livery is active");
    cx.simulate_click(reroll_btn.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        let saved = s
            .agent
            .sessions
            .read(cx)
            .library()
            .computer_identities
            .get("project-a")
            .cloned()
            .expect("project-a identity persisted");
        assert_eq!(
            saved.banner,
            Some(ComputerBanner::Livery {
                family: LiveryFamily::Stars,
                seed: reroll_livery_seed(initial_stars_seed),
            })
        );
    });

    // Choosing Neutral turns off the livery cleanly while keeping identical preview & banner height.
    let preview_height_livery = cx
        .debug_bounds("inspector-banner-preview")
        .expect("livery preview")
        .size
        .height;
    let neutral_swatch = cx
        .debug_bounds("inspector-banner-color-none")
        .expect("Neutral banner option");
    cx.simulate_click(neutral_swatch.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("launcher-place-livery").is_none());
    let preview_height_neutral = cx
        .debug_bounds("inspector-banner-preview")
        .expect("neutral preview")
        .size
        .height;
    assert!(
        (preview_height_livery - preview_height_neutral).abs() < px(0.5),
        "Appearance preview banner height must match across Livery and Neutral ({preview_height_livery:?} vs {preview_height_neutral:?})"
    );
    view.read_with(cx, |s, cx| {
        let saved = s
            .agent
            .sessions
            .read(cx)
            .library()
            .computer_identities
            .get("project-a")
            .cloned()
            .expect("project-a identity persisted");
        assert_eq!(saved.banner, Some(ComputerBanner::Neutral));
    });

    let back_btn = cx
        .debug_bounds("inspector-appearance-back")
        .expect("Back button in Appearance subview");
    cx.simulate_click(back_btn.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("inspector-settings-appearance").is_some());
    assert!(cx.debug_bounds("inspector-banner-preview").is_none());

    // 4. Product/Account settings must NOT expose a global livery picker — livery belongs
    //    strictly to each computer (`Page::CloudComputer` / inline Computer Settings).
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Account, w, cx));
    draw(cx);
    assert!(
        cx.debug_bounds("space-livery-settings").is_none(),
        "Settings -> Account must not show a product-wide livery picker"
    );

    // 5. Full Settings -> Cloud Computer puts functional toggles first and collapses
    //    Appearance by default until clicked.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::CloudComputer, w, cx));
    draw(cx);
    let stream_toggle = cx
        .debug_bounds("cloud-computer-stream-toggle")
        .expect("Show screen toggle at top of Cloud Computer settings");
    let appearance_toggle = cx
        .debug_bounds("cloud-computer-appearance-toggle")
        .expect("Collapsed Appearance row in Cloud Computer settings");
    assert!(
        stream_toggle.origin.y < appearance_toggle.origin.y,
        "functional toggles stay above Appearance"
    );
    assert!(
        cx.debug_bounds("cloud-computer-banner-preview").is_none(),
        "Appearance picker is collapsed by default in Cloud Computer settings"
    );
    cx.simulate_click(appearance_toggle.center(), Modifiers::none());
    draw(cx);

    assert!(cx.debug_bounds("cloud-computer-banner-preview").is_some());
    let topo_card = cx
        .debug_bounds("cloud-computer-banner-livery-topo")
        .expect("Topo livery card in Cloud Computer settings");
    cx.simulate_click(topo_card.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);

    assert!(
        cx.debug_bounds("launcher-place-livery").is_some(),
        "livery chosen in Cloud Computer settings applies live to the composer banner"
    );
    view.read_with(cx, |s, cx| {
        let lib = s.agent.sessions.read(cx).library();
        let saved = lib
            .computer_identities
            .get("project-a")
            .expect("project-a identity persisted");
        assert!(matches!(
            saved.banner,
            Some(ComputerBanner::Livery {
                family: LiveryFamily::Topo,
                ..
            })
        ));
        // Per-computer isolation: local `This Mac` was never mutated by editing `project-a`.
        assert!(!lib.computer_identities.contains_key("local"));
    });

    // 5. Returning to This Mac restores its independent Neutral banner.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let this_mac = cx
        .debug_bounds("place-machine-local")
        .expect("This Mac row in place menu");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    settle_cloud(&view, cx, "returned to This Mac", &|s, cx| {
        !s.agent.launcher.read(cx).is_hosted() && s.hosted_project(cx).is_none()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-place-livery").is_none(),
        "returning to This Mac keeps its independent neutral banner"
    );
}

#[gpui::test]
fn ade_sidebar_click_computer_restores_chat_preserving_drawer_while_chevron_folds(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1360.), px(860.)));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.cloud_computer_screen = true;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    // Seed and activate a local conversation card in the center pane.
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    sessions.update(cx, |s, cx| {
        s.add_saved_session_for_test("Existing local chat", None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let chat_row = cx
        .debug_bounds("agent-sidebar-row-0")
        .expect("local chat row rendered");
    cx.simulate_click(chat_row.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let active_card_id = sessions.read_with(cx, |s, _| {
        s.shown()
            .expect("local chat card is open in center")
            .to_owned()
    });
    view.read_with(cx, |s, cx| {
        assert!(!s.sidebar.read(cx).open(cx), "right drawer starts closed");
    });

    // 1. Clicking the Cloud Computer's chevron ONLY folds/unfolds without opening
    //    the right drawer or leaving the active chat.
    let cloud_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-project-a")
        .expect("project-a chevron");
    cx.simulate_click(cloud_chevron.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(
            !s.sidebar.read(cx).open(cx),
            "clicking chevron must not open the right drawer"
        );
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(active_card_id.as_str()),
            "clicking chevron keeps the active chat intact"
        );
    });

    // 2. The heading changes computer without requesting its files.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a heading");
    cx.simulate_click(
        point(cloud_row.origin.x + px(42.), cloud_row.center().y),
        Modifiers::none(),
    );
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.sidebar.read(cx).open(cx));
        assert!(s.sidebar.read(cx).is(Surface::Files));
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"));
        assert!(
            s.agent.bench.read(cx).active_blank_launcher().is_some(),
            "clicking a computer row jumps center pane to a blank New Chat"
        );
        assert_eq!(
            s.agent.launcher.read(cx).effective_cloud_project().as_deref(),
            Some("project-a"),
            "new chat composer targets the clicked Cloud Computer"
        );
    });
    command(&view, cx, Command::ToggleFiles);
    settle_cloud(&view, cx, "project-a workspace synced for drawer", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
    });
    draw(cx);

    // 3. Re-opening the saved local chat and right-clicking `project-a` ->
    //    `Computer settings` restores the Cloud card without destroying the local chat.
    let chat_row = cx
        .debug_bounds("agent-sidebar-row-0")
        .expect("local chat row rendered");
    cx.simulate_click(chat_row.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a heading");
    let click_pt = point(cloud_row.origin.x + px(42.), cloud_row.center().y);
    cx.simulate_mouse_down(click_pt, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(click_pt, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-inspect-files").is_none());
    assert!(cx.debug_bounds("agent-sidebar-inspect-screen").is_none());
    assert!(cx.debug_bounds("agent-sidebar-new-cloud-machine").is_none());
    assert!(
        cx.debug_bounds("agent-sidebar-customize-computer")
            .is_some()
    );
    let inspect_settings = cx
        .debug_bounds("agent-sidebar-inspect-settings")
        .expect("Computer settings item in right-click menu");
    cx.simulate_click(inspect_settings.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::ComputerSettings, cx));
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"));
        let sessions = s.agent.sessions.read(cx);
        assert_ne!(sessions.shown(), Some(active_card_id.as_str()));
        assert!(sessions.context().matches_cloud("project-a"));
        assert!(sessions.library().card(&active_card_id).is_some());
    });

    click_drawer_control(cx, "inspector-settings-back");
    view.read_with(cx, |s, cx| {
        assert!(s.right_shows(Surface::Files, cx));
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"));
    });

    // 4. Clicking This Mac restores the exact chat and the local file drawer.
    let local_row = cx
        .debug_bounds("agent-sidebar-machine")
        .expect("This Mac heading");
    cx.simulate_click(
        point(local_row.origin.x + px(42.), local_row.center().y),
        Modifiers::none(),
    );
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.sidebar.read(cx).open(cx));
        assert!(s.right_shows(Surface::Files, cx));
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(active_card_id.as_str())
        );
        assert!(
            !s.agent.launcher.read(cx).is_cloud_target(),
            "new chat composer targets This Mac"
        );
    });
}

#[gpui::test]
fn computer_menu_scopes_access_to_the_target_and_confirms_member_changes(cx: &mut TestAppContext) {
    use po_client::cloud_access::account::model::ApiRequest;
    use crate::features::cloud::{CatalogState, account};
    use std::sync::{Arc, Mutex};
    let changes = Arc::new(Mutex::new(Vec::new()));
    let log = changes.clone();
    let base = cloud_project_responder();
    let responder = Arc::new(move |request: &ApiRequest| {
        let project = serde_json::json!({
            "id": "project-a", "name": "Bondi", "org_id": "org-personal",
            "capabilities": ["project.member.manage"], "visibility": "private"
        });
        let person = serde_json::json!({"user_id":"guest", "role":"editor", "display_name":"Ada"});
        let data = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/projects/") => serde_json::json!([project]),
            ("GET", "/projects/project-a") => project,
            ("GET", "/organizations/org-personal/members") => serde_json::json!([person]),
            ("GET", "/projects/project-a/members") => {
                let mut members = vec![serde_json::json!({"user_id":"owner","role":"admin"})];
                if log.lock().unwrap().last() == Some(&"grant") {
                    members.push(person);
                }
                serde_json::json!(members)
            }
            ("POST", "/projects/project-a/members") => {
                assert_eq!(
                    request.body,
                    Some(serde_json::json!({"user_id":"guest","role":"editor"}))
                );
                log.lock().unwrap().push("grant");
                serde_json::Value::Null
            }
            ("DELETE", "/projects/project-a/members/guest") => {
                log.lock().unwrap().push("remove");
                serde_json::Value::Null
            }
            _ => return base(request),
        };
        Ok(serde_json::json!({"code":0, "data":data}))
    });
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = Default::default();
                },
                cx,
            );
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "access catalog", &|s, cx| {
        matches!(&s.cloud.read(cx).catalog.read(cx).state,
            CatalogState::Ready(entries) if entries.iter().any(|e| e.can_manage_members))
    });
    draw(cx);
    let tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .unwrap()
        .center();
    cx.simulate_mouse_down(tile, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(tile, MouseButton::Right, Modifiers::none());
    draw(cx);
    click_drawer_control(cx, "agent-sidebar-manage-access");
    for expected in [0, 1] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.debug_bounds("machine-access-guest").is_none() {
            view.update_in(cx, |s, w, cx| s.receive(w, cx));
            cx.run_until_parked();
            draw(cx);
            assert!(
                std::time::Instant::now() < deadline,
                "member list failed to load"
            );
        }
        assert!(cx.debug_bounds("machine-access-owner").is_none());
        let btn = cx.debug_bounds("machine-access-guest").unwrap();
        cx.simulate_mouse_move(btn.center(), None, Modifiers::none());
        click_drawer_control(cx, "machine-access-guest");
        assert_eq!(changes.lock().unwrap().len(), expected);
        click_drawer_control(cx, "access-confirm");
    }
    settle_cloud(&view, cx, "changes saved", &|_, _| {
        changes.lock().unwrap().len() == 2
    });
    assert_eq!(*changes.lock().unwrap(), vec!["grant", "remove"]);
    view.read_with(cx, |s, cx| {
        assert!(s.active_context(cx).machine().is_local())
    });
}

#[gpui::test]
fn ade_delete_cloud_computer_requires_fresh_access_and_keeps_inactive_target_inactive(
    cx: &mut TestAppContext,
) {
    use crate::features::cloud::account;
    use po_client::cloud_access::account::{Error, model::ApiRequest};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    let offline = Arc::new(AtomicBool::new(false));
    let deletes = Arc::new(AtomicUsize::new(0));
    let down = offline.clone();
    let requests = deletes.clone();
    let base = cloud_project_responder();
    let responder = Arc::new(move |request: &ApiRequest| {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/projects/") if down.load(Ordering::SeqCst) => Err(Error::Unavailable),
            ("GET", "/projects/") => {
                let rows = if requests.load(Ordering::SeqCst) == 0 {
                    serde_json::json!([{
                        "id": "project-a", "org_id": "org-personal", "name": "Bondi",
                        "capabilities": ["project.delete"]
                    }])
                } else {
                    serde_json::json!([])
                };
                Ok(serde_json::json!({"code": 0, "data": rows}))
            }
            ("DELETE", path) => {
                assert_eq!(path, "/projects/project-a");
                requests.fetch_add(1, Ordering::SeqCst);
                Ok(serde_json::json!({"code": 0, "data": {
                    "project_id": "project-a", "deletion_job_id": "job", "status": "pending"
                }}))
            }
            _ => base(request),
        }
    });
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = Default::default();
                },
                cx,
            );
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    let ready = |s: &Shell, cx: &App| {
        s.cloud
            .read(cx)
            .catalog
            .read(cx)
            .delete_permission("project-a", cx)
            .is_ok()
    };
    settle_cloud(&view, cx, "verified delete grant", &ready);
    let menu = |cx: &mut VisualTestContext, selector: &'static str| {
        draw(cx);
        let pt = cx.debug_bounds(selector).expect("computer tile").center();
        cx.simulate_mouse_down(pt, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(pt, MouseButton::Right, Modifiers::none());
        draw(cx);
    };
    menu(cx, "agent-sidebar-grid-machine-local");
    assert!(cx.debug_bounds("agent-sidebar-inspect-settings").is_some());
    assert!(cx.debug_bounds("agent-sidebar-delete-computer").is_none());
    cx.simulate_keystrokes("escape");
    menu(cx, "agent-sidebar-grid-machine-project-a");
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.update(cx, |s, cx| {
        assert_eq!(s.top_dialog(cx).as_deref(), Some("ConfirmProject"));
        offline.store(true, Ordering::SeqCst);
        s.refresh_cloud_catalog(true, cx);
    });
    settle_cloud(
        &view,
        cx,
        "failed refresh revokes pending confirmation",
        &|s, cx| s.cloud.read(cx).catalog.read(cx).refresh_failed && s.top_dialog(cx).is_none(),
    );
    menu(cx, "agent-sidebar-grid-machine-project-a");
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.read_with(cx, |s, cx| assert!(s.top_dialog(cx).is_none()));
    offline.store(false, Ordering::SeqCst);
    click_drawer_control(cx, "agent-sidebar-retry-permissions");
    settle_cloud(&view, cx, "retry restores access", &ready);
    assert_eq!(deletes.load(Ordering::SeqCst), 0);
    menu(cx, "agent-sidebar-grid-machine-project-a");
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.update_in(cx, |s, window, cx| {
        let actions = s.chrome.read(cx).project_actions.clone();
        actions.update(cx, |a, cx| {
            a.confirm_project_change(window, cx);
            a.confirm_project_change(window, cx);
        });
    });
    settle_cloud(&view, cx, "inactive computer deleted", &|s, cx| {
        deletes.load(Ordering::SeqCst) > 0
            && s.cloud
                .read(cx)
                .catalog
                .read(cx)
                .visible_projects(cx)
                .is_empty()
            && s.top_dialog(cx).is_none()
    });
    assert_eq!(deletes.load(Ordering::SeqCst), 1);
    view.read_with(cx, |s, cx| {
        assert!(s.active_context(cx).machine().is_local())
    });
}

#[gpui::test]
fn ade_delete_cloud_computer_menu_and_settings_share_confirmation(cx: &mut TestAppContext) {
    use crate::features::cloud::{CatalogState, account};
    use crate::ui::components::{ComputerIdentity, ComputerShape};
    use po_client::cloud_access::account::model::ApiRequest;
    use std::sync::{Arc, Mutex};

    let deleted_ids: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let deleted_r = deleted_ids.clone();
    let base = cloud_project_responder();
    let responder = Arc::new(move |request: &ApiRequest| {
        let method = request.method.as_str();
        let path = request.path.as_str();
        if method == "DELETE" && path.starts_with("/projects/") {
            let pid = path.trim_start_matches("/projects/").to_owned();
            deleted_r.lock().unwrap().push(pid);
            return Ok(serde_json::json!({"code": 0, "data": null}));
        }
        if method == "GET" && (path == "/projects/" || path == "/projects") {
            let deleted = deleted_r.lock().unwrap();
            let mut list = Vec::new();
            if !deleted.iter().any(|id| id == "project-a") {
                list.push(serde_json::json!({
                    "id": "project-a",
                    "name": "Bondi",
                    "org_id": "org-personal",
                    "updated_at": "2026-10-02T00:00:00Z",
                    "capabilities": ["project.delete", "project.settings.manage"]
                }));
            }
            if !deleted.iter().any(|id| id == "project-b") {
                list.push(serde_json::json!({
                    "id": "project-b",
                    "name": "ReadOnly",
                    "org_id": "org-personal",
                    "updated_at": "2026-10-01T00:00:00Z",
                    "capabilities": []
                }));
            }
            return Ok(serde_json::json!({"code": 0, "data": list}));
        }
        base(request)
    });

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(900.)));
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "two cloud computers loaded", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if entries.len() == 2
            )
    });
    draw(cx);

    // Give `project-a` a custom computer identity so we verify delete cleans it up too.
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.set_computer_identity(
                "project-a".into(),
                ComputerIdentity {
                    name: Some("My Bondi".into()),
                    shape: ComputerShape::IMacG3,
                    color: 0x628098,
                    banner_color: None,
                    banner: None,
                },
                cx,
            );
        });
    });
    draw(cx);

    // A read-only row explains the unavailable action without opening a dialog.
    let readonly_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-b")
        .expect("project-b heading");
    let ro_pt = point(readonly_row.origin.x + px(42.), readonly_row.center().y);
    cx.simulate_mouse_down(ro_pt, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(ro_pt, MouseButton::Right, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-manage-access").is_none());
    assert!(cx.debug_bounds("agent-sidebar-retry-permissions").is_none());
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.read_with(cx, |s, cx| assert!(s.top_dialog(cx).is_none()));
    assert!(deleted_ids.lock().unwrap().is_empty());
    cx.simulate_keystrokes("escape");
    draw(cx);

    // The menu targets the clicked computer, even while This Mac is active.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a heading");
    let pt = point(cloud_row.origin.x + px(42.), cloud_row.center().y);
    cx.simulate_mouse_down(pt, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(pt, MouseButton::Right, Modifiers::none());
    draw(cx);
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.update_in(cx, |s, window, cx| {
        assert!(s.active_context(cx).machine().is_local());
        assert_eq!(s.top_dialog(cx).as_deref(), Some("ConfirmProject"));
        let actions = s.chrome.read(cx).project_actions.clone();
        let confirm = actions.read(cx).confirm.as_ref().unwrap();
        assert!(confirm.computer_copy);
        assert_eq!(confirm.target.name(), "My Bondi");
        actions.update(cx, |a, cx| a.close_project_dialog(window, cx));
    });
    draw(cx);
    assert!(deleted_ids.lock().unwrap().is_empty());

    // The settings entry point remains available for the active computer.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a heading");
    cx.simulate_click(
        point(cloud_row.origin.x + px(42.), cloud_row.center().y),
        Modifiers::none(),
    );
    settle_cloud(&view, cx, "project-a hosted and live", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).is_cloud_live("project-a")
    });
    view.update(cx, |s, cx| {
        s.sidebar.update(cx, |sb, cx| sb.open_computer_settings(cx));
    });
    draw(cx);

    // Computer Settings exposes `Delete computer…` and opens the confirmation dialog.
    let settings_delete = cx
        .debug_bounds("inspector-settings-delete-computer")
        .expect("Delete computer button in right-sidebar Computer Settings");
    cx.simulate_click(settings_delete.center(), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.top_dialog(cx).as_deref(), Some("ConfirmProject"));
        assert!(
            s.chrome
                .read(cx)
                .project_actions
                .read(cx)
                .confirm
                .as_ref()
                .is_some_and(|c| c.computer_copy),
            "ADE delete confirmation uses Cloud Computer framing"
        );
    });
    // Cancel dismisses cleanly without calling DELETE.
    view.update_in(cx, |s, window, cx| {
        let actions = s.chrome.read(cx).project_actions.clone();
        actions.update(cx, |a, cx| a.close_project_dialog(window, cx));
    });
    draw(cx);
    assert!(deleted_ids.lock().unwrap().is_empty());

    // Confirming from the menu removes exactly the intended computer.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("project-a heading");
    let click_pt = point(cloud_row.origin.x + px(42.), cloud_row.center().y);
    cx.simulate_mouse_down(click_pt, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(click_pt, MouseButton::Right, Modifiers::none());
    draw(cx);
    click_drawer_control(cx, "agent-sidebar-delete-computer");
    view.update_in(cx, |s, window, cx| {
        assert_eq!(s.top_dialog(cx).as_deref(), Some("ConfirmProject"));
        let actions = s.chrome.read(cx).project_actions.clone();
        actions.update(cx, |a, cx| a.confirm_project_change(window, cx));
    });
    settle_cloud(
        &view,
        cx,
        "deleted project-a removed and fell back to This Mac",
        &|s, cx| {
            !deleted_ids.lock().unwrap().is_empty()
                && s.hosted_project(cx).is_none()
                && !s.agent.launcher.read(cx).is_cloud_target()
                && matches!(
                    s.cloud.read(cx).catalog.read(cx).state,
                    CatalogState::Ready(ref entries) if entries.iter().all(|e| e.id != "project-a")
                )
        },
    );
    draw(cx);
    assert_eq!(*deleted_ids.lock().unwrap(), vec!["project-a".to_owned()]);
    view.read_with(cx, |s, cx| {
        assert!(
            !s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "deleted Cloud Computer is evicted from MachinePool"
        );
        assert!(
            !s.agent
                .sessions
                .read(cx)
                .library()
                .computer_identities
                .contains_key("project-a"),
            "deleted Cloud Computer custom identity is cleaned up"
        );
        assert_eq!(
            s.sidebar.read(cx).hosted_project(cx),
            None,
            "right sidebar falls back to This Mac after deleting the active Cloud Computer"
        );
    });
}

/// The sidebar's design language (`ade-sidebar-redesign/language.html`):
/// providers are equals, so every row names its own provider in every layout
/// and no computer carries a default one; the preview's "more" toggle is three
/// dots, not words.
#[gpui::test]
fn every_row_names_its_provider_and_no_computer_has_a_default(cx: &mut TestAppContext) {
    use crate::agent::contract::runtime::Runtime;
    use crate::features::settings::Page;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let cards: Vec<String> = sessions.update(cx, |s, cx| {
        let mut out: Vec<String> = (0..5)
            .map(|n| s.add_saved_session_for_test(&format!("Codex task {n}"), None))
            .collect();
        let claude = s.add_saved_session_for_test("Claude task", None);
        s.set_runtime_for_test(&claude, Runtime::from_static("claude"));
        out.push(claude);
        cx.notify();
        out
    });
    cx.run_until_parked();
    draw(cx);
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let switch_layout =
        |view: &Entity<Shell>, cx: &mut VisualTestContext, selector: &'static str| {
            view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
            cx.run_until_parked();
            draw(cx);
            let seg = sidebar_setting(cx, selector);
            cx.simulate_click(seg.center(), Modifiers::none());
            cx.run_until_parked();
            super::appearance_settings::click_appearance(cx, "appearance-done");
            command(view, cx, Command::Escape);
            cx.run_until_parked();
            draw(cx);
        };

    // Default and Grid: every row leads with its own provider, whatever it is.
    for layout in ["", "experimental-left-sidebar-layout-computer-grid"] {
        if !layout.is_empty() {
            switch_layout(&view, cx, layout);
        }
        // The complete group and its search results both preserve each provider.
        if !layout.is_empty() {
            assert!(cx.debug_bounds("agent-sidebar-group-count-home").is_some());
            for card in &cards {
                assert!(cx.debug_bounds(leak(format!("agent-sidebar-card-mark-{card}"))).is_some());
            }
            command(&view, cx, Command::SearchSessions);
            cx.run_until_parked();
            draw(cx);
        }
        for card in &cards {
            assert!(
                cx.debug_bounds(leak(format!("agent-sidebar-card-mark-{card}")))
                    .is_some(),
                "{layout:?}: every row leads with its provider"
            );
        }
        assert!(
            cx.debug_bounds("agent-sidebar-machine-agent-local")
                .is_none()
        );
    }

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-search").is_none());

    // Two-line: every row's second line carries its provider; the hidden
    // rows sit behind three dots, not a "N more" label.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-two-line");
    let shown: Vec<&String> = cards
        .iter()
        .filter(|c| {
            cx.debug_bounds(leak(format!("agent-sidebar-two-line-row-{c}")))
                .is_some()
        })
        .collect();
    assert!(!shown.is_empty());
    for card in shown {
        assert!(
            cx.debug_bounds(leak(format!("agent-sidebar-two-line-provider-logo-{card}")))
                .is_some(),
            "every two-line row names its provider"
        );
    }
    assert!(
        cx.debug_bounds("agent-sidebar-show-more-dots-local")
            .is_some()
    );
}

/// Experimental left-sidebar layout routing (`LeftSidebarLayout`): switches
/// live via Settings → Experimental Features → Left Sidebar Features across
/// `Default` (existing tree with vertical guides), `ComputerRail` (Scheme H),
/// `MachineSections` (Scheme E, 3-card preview cap + More toggle), and
/// `TwoLine` (two-line view with icon-only provider logos) while keeping all
/// existing logos, marks, and card selection intact.
#[gpui::test]
fn left_sidebar_layout_routes_between_grid_tree_rail_sections_and_two_line_via_experimental_flag(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::{LeftSidebarLayout, Page};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let cards: Vec<String> = sessions.update(cx, |s, cx| {
        let out = vec![
            s.add_saved_session_for_test("Alpha task", None),
            s.add_saved_session_for_test("Beta task", None),
            s.add_saved_session_for_test("Gamma task", None),
            s.add_saved_session_for_test("Delta task", None),
        ];
        s.set_card_updated_at_for_test(&out[3], crate::clock::now_ms() - 5 * 60 * 1_000);
        cx.notify();
        out
    });
    // Select the first card (newest loose card is `Delta task` at index 0) so
    // `Alpha task` sits in the tail past the 3-card preview cap.
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&cards[3], w, cx));
    cx.run_until_parked();
    draw(cx);

    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let switch_layout = |view: &Entity<Shell>, cx: &mut VisualTestContext, selector: &'static str| {
        view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
        cx.run_until_parked();
        draw(cx);
        let seg = sidebar_setting(cx, selector);
        cx.simulate_click(seg.center(), Modifiers::none());
        cx.run_until_parked();
        super::appearance_settings::click_appearance(cx, "appearance-done");
        command(view, cx, Command::Escape);
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("agent-sidebar-overview").is_none());
    };

    // 1. Tree: the computer tree with vertical guide line.
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::Tree
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-computer-rail").is_none());
    assert!(cx.debug_bounds("agent-sidebar-section-heading-local").is_none());

    // 2. Computer Rail (Scheme H): minimal vertical logo rail (no "All chats"),
    // defaults directly to This Mac with clean single-line rows.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-computer-rail");
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::ComputerRail
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-rail").is_some());
    assert!(cx.debug_bounds("agent-sidebar-rail-search-wrap").is_none());
    assert!(cx.debug_bounds("agent-sidebar-rail-all").is_none());
    assert!(cx.debug_bounds("agent-sidebar-rail-header-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-rail-machine-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_none());

    // 3. Machine Sections (Scheme E): no vertical guides, 3-card preview cap + More toggle.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-machine-sections");
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::MachineSections
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-rail").is_none());
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-section-heading-local").is_some());
    // Computer logo (20px avatar slot centered on 16px ComputerMark) and Provider
    // logo (16px card_mark) align on the exact same vertical column axis.
    let machine_mark = cx
        .debug_bounds("agent-sidebar-machine-mark-section-local")
        .expect("This Mac computer mark slot in MachineSections");
    let card_mark = cx
        .debug_bounds(leak(format!("agent-sidebar-card-mark-{}", cards[3])))
        .expect("Provider logo in MachineSections");
    assert!(
        (machine_mark.center().x - card_mark.center().x).abs() < px(0.5),
        "computer logo and provider logo centers align in MachineSections: machine={machine_mark:?}, card={card_mark:?}"
    );
    // In MachineSections (with computer logo shown), the computer logo slot IS
    // the expand/collapse toggle (no separate right-side chevron): clicking it
    // folds/unfolds the computer directly in place.
    let morphed_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-section-local")
        .expect("computer logo morphs into expand/collapse button in place");
    assert!(
        (morphed_chevron.center().x - machine_mark.center().x).abs() < px(0.5),
        "expand/collapse toggle occupies the computer logo slot: chevron={morphed_chevron:?}, mark={machine_mark:?}"
    );
    assert_eq!(
        morphed_chevron.size,
        size(
            px(crate::theme::metric::TREE_ROW_ACTION_SIZE),
            px(crate::theme::metric::TREE_ROW_ACTION_SIZE),
        ),
        "expand/collapse button matches the 24x24 RowActionButton size"
    );
    cx.simulate_click(morphed_chevron.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_none(),
        "clicking computer logo toggle folds the computer's chats"
    );
    let morphed_chevron = cx
        .debug_bounds("agent-sidebar-machine-chevron-section-local")
        .expect("folded computer logo toggle stays clickable");
    cx.simulate_click(morphed_chevron.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-0").is_some(),
        "clicking computer logo toggle again unfolds the computer's chats"
    );
    let show_more = cx
        .debug_bounds("agent-sidebar-show-more-local")
        .expect("More (1) button appears when >3 loose cards exist");
    assert!(
        cx.debug_bounds("agent-sidebar-row-3").is_none(),
        "4th card starts hidden behind More (1)"
    );
    cx.simulate_click(show_more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-row-3").is_some(),
        "Clicking More expands the remaining cards"
    );

    // 4. Two-line view: tiny leading dot, provider logo followed directly by
    // relative time/date, and contextual sub-options (hide computer logo, section cap).
    switch_layout(&view, cx, "experimental-left-sidebar-layout-two-line");
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::TwoLine
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-section-heading-local").is_some());
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-two-line-row-{}", cards[3])))
            .is_some(),
        "TwoLine renders two-line card rows"
    );
    let logo_bounds = cx
        .debug_bounds(leak(format!(
            "agent-sidebar-two-line-provider-logo-{}",
            cards[3]
        )))
        .expect("TwoLine renders the provider logo on the left of line 2");
    let dot_bounds = cx
        .debug_bounds(leak(format!("agent-sidebar-two-line-dot-{}", cards[3])))
        .expect("TwoLine renders the leading dot slot aligned under the computer logo");
    // `cards[3]` is shown, so its saved Codex chat reopens and its mark
    // depends on whether this host can resume Codex (Linux CI drew one).
    // `cards[2]` was never opened, so it is idle on every host.
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-two-line-dot-{}", cards[2])))
            .is_some(),
        "the never-opened row is drawn with its dot slot"
    );
    assert!(
        cx.debug_bounds(leak(format!(
            "agent-sidebar-two-line-active-dot-{}",
            cards[2]
        )))
        .is_none(),
        "idle rows in TwoLine draw no bullet dot (only running/waiting/failed draw an active dot)"
    );
    let two_line_machine_mark = cx
        .debug_bounds("agent-sidebar-machine-mark-section-local")
        .expect("This Mac computer mark slot in TwoLine");
    assert!(
        (two_line_machine_mark.center().x - dot_bounds.center().x).abs() < px(0.5),
        "two-line leading dot centers under computer logo: machine={two_line_machine_mark:?}, dot={dot_bounds:?}"
    );
    let time_bounds = cx
        .debug_bounds(leak(format!("agent-sidebar-two-line-time-{}", cards[3])))
        .expect("TwoLine renders the relative time / date at the start of line 2");
    assert!(
        time_bounds.right() < logo_bounds.left()
            && logo_bounds.left() - time_bounds.right() <= px(10.),
        "relative time/date sits on the left with icon-only provider logo tightly right next to it: time={time_bounds:?}, logo={logo_bounds:?}"
    );
    assert!(
        (logo_bounds.center().y - time_bounds.center().y).abs() < px(6.),
        "provider logo and relative time/date sit on the same second line: logo={logo_bounds:?}, time={time_bounds:?}"
    );
    assert!(
        cx.debug_bounds(leak(format!(
            "agent-sidebar-two-line-provider-name-{}",
            cards[3]
        )))
        .is_none(),
        "TwoLine shows only the icon-only provider logo next to relative time, with no provider name text"
    );

    // Sub-option: hide computer logo in TwoLine view.
    switch_layout(&view, cx, "experimental-left-sidebar-computer-logo-hide");
    view.read_with(cx, |s, cx| {
        assert!(s.prefs.store.read(cx).state.experimental.left_sidebar_hide_computer_logo);
    });
    assert!(
        cx.debug_bounds("agent-sidebar-machine-mark-section-local").is_none(),
        "hiding computer logo removes ComputerMark from section heading"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-section-heading-local").is_some(),
        "section heading text remains visible when computer logo is hidden"
    );

    // Restore computer logo = Show so subsequent assertions stay clean.
    switch_layout(&view, cx, "experimental-left-sidebar-computer-logo-show");
    assert!(cx.debug_bounds("agent-sidebar-machine-mark-section-local").is_some());

    // Sub-option: toggle ComputerRail single-computer rows to Two-line.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-computer-rail");
    switch_layout(&view, cx, "experimental-left-sidebar-rail-row-two-line");
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-two-line-row-{}", cards[3])))
            .is_some(),
        "ComputerRail single-computer view supports Two-line sub-option"
    );

    // The selected system mark shares the chat icon column below the picker.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-computer-grid");
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::ComputerGrid
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-rail").is_none());
    assert!(
        cx.debug_bounds("agent-sidebar-new-thread").is_none(),
        "ComputerGrid puts New chat (✎) on the right of the computer header instead of a separate row"
    );
    assert!(
        cx.debug_bounds("agent-sidebar-rail-search-wrap").is_none(),
        "ComputerGrid omits the header search icon (keeping ⌘K)"
    );
    let grid_bounds = cx
        .debug_bounds("agent-sidebar-computer-grid")
        .expect("ComputerGrid renders top computer tile grid");
    let grid_local = cx
        .debug_bounds("agent-sidebar-grid-machine-local")
        .expect("This Mac square tile appears in ComputerGrid");
    let grid_header = cx
        .debug_bounds("agent-sidebar-rail-header-local")
        .expect("Selected computer header renders below ComputerGrid");
    let grid_title = cx
        .debug_bounds("agent-sidebar-rail-header-title")
        .expect("Selected computer title renders inside header");
    assert!(
        cx.debug_bounds("agent-sidebar-rail-header-count-local")
            .is_none(),
        "Computer header omits the chat count number"
    );
    let grid_os = cx
        .debug_bounds("agent-sidebar-rail-header-os-local")
        .expect("This computer always shows a system mark");
    let grid_more = cx
        .debug_bounds("agent-sidebar-rail-more-wrap-local")
        .expect("Three-dot menu renders inside header");
    let grid_new = cx
        .debug_bounds("agent-sidebar-rail-new-wrap-local")
        .expect("Primary ✎ New chat button renders on right of header");
    let grid_card_mark = cx
        .debug_bounds(leak(format!("agent-sidebar-card-mark-{}", cards[3])))
        .expect("First chat row Provider logo renders directly under header");
    let edge = px(crate::theme::control_compact());
    assert_eq!(grid_local.size, size(edge, edge));
    assert_eq!(grid_header.size.height, px(32.));
    let inset = px(crate::app::chrome::window_frame::title_bar::leading_inset(0.)
        + crate::theme::metric::TITLEBAR_CONTENT_START);
    let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
    assert_eq!(grid_local.left(), grid_bounds.left() + inset);
    assert!(grid_local.right() <= add.left() && add.right() <= grid_bounds.right());
    assert_eq!(grid_bounds.size.height, px(48.));
    assert_eq!(grid_local.center().y, grid_bounds.center().y);
    assert!(
        grid_bounds.bottom() <= grid_header.top() + px(6.)
            && grid_header.bottom() <= grid_card_mark.top() + px(12.),
        "Vertical order is Grid -> This Mac header -> chats immediately below: grid={grid_bounds:?}, header={grid_header:?}, card={grid_card_mark:?}"
    );
    assert_eq!(grid_os.size, size(px(16.), px(16.)));
    assert_eq!(grid_os.center().x, grid_card_mark.center().x);
    assert_eq!(grid_os.center().y, grid_header.center().y);
    assert!(
        grid_os.right() < grid_title.left()
            && grid_title.left() - grid_os.right() <= px(10.)
            && grid_more.left() >= grid_title.right() - px(1.)
            && grid_more.left() - grid_title.right() <= px(10.)
            && grid_more.right() + px(10.) < grid_new.left(),
        "System mark, name, menu, then New chat: {grid_os:?} {grid_title:?} {grid_more:?} {grid_new:?}"
    );
    switch_layout(&view, cx, "experimental-left-sidebar-grid-row-two-line");
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-two-line-row-{}", cards[3])))
            .is_some(),
        "ComputerGrid supports Two-line row style sub-option"
    );

    // Arc changes only the picker. The path header and grid row preference survive.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-arc");
    let dock = cx.debug_bounds("agent-sidebar-arc-dock").unwrap();
    let footer = cx.debug_bounds("agent-sidebar-account-footer").unwrap();
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
    let header = cx.debug_bounds("agent-sidebar-rail-header-local").unwrap();
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_none());
    assert_eq!(header.top(), grid_header.top());
    assert_eq!(header.size, grid_header.size);
    assert!(footer.bottom() <= dock.top());
    assert!(local.top() >= dock.top() && local.bottom() <= dock.bottom());
    assert!(local.right() <= add.left());
    assert_eq!(local.center().y, add.center().y);
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-two-line-row-{}", cards[3])))
            .is_some()
    );

    // Switch back to Tree: vertical tree guides return live.
    switch_layout(&view, cx, "experimental-left-sidebar-layout-tree");
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.prefs.store.read(cx).state.experimental.left_sidebar_layout,
            LeftSidebarLayout::Tree
        );
    });
    assert!(cx.debug_bounds("agent-sidebar-guide-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-arc-dock").is_none());
    assert!(cx.debug_bounds("agent-sidebar-section-heading-local").is_none());
}

#[gpui::test]
fn ade_view_collapsed_sidebar_and_header_never_leak_ide_project_context_rail_or_coachmarks(
    cx: &mut TestAppContext,
) {
    use crate::app::chrome::Popover;
    use crate::features::settings::{RecentProject, WorkspaceView};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    // Open a real local folder so `shows_project()` is true (the exact
    // condition that previously leaked IDE's `project_context` into ADE View)
    // and enable IDE's `project_switcher_rail` to verify strict rail isolation.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# Isolation Test\n").unwrap();
    let folder = dir.path().to_path_buf();
    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    view.update_in(cx, |s, w, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(
                |p| {
                    p.project_switcher_rail = true;
                    p.experimental.hidden_header = true;
                    p.recent_projects.push(RecentProject {
                        path: folder.clone(),
                        name: folder_name.clone(),
                        opened_at: 1,
                        shared_folder_id: None,
                        fs_identity: None,
                    });
                },
                cx,
            );
        });
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(folder.clone()));
        });
        s.receive(w, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |s, cx| s.workspace_root(cx).is_some()) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "folder failed to open");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let rail_selector: &'static str =
        Box::leak(format!("rail-project-{folder_name}").into_boxed_str());

    // 1. Headerless ADE View with collapsed left sidebar:
    // ONLY the clean sidebar expand button appears — zero IDE project_context,
    // zero ProjectSwitcherRail, zero IDE livery strip.
    command(&view, cx, Command::ToggleExplorer);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.panes.read(cx).explorer().open, "left sidebar collapsed");
        assert_eq!(
            s.active_rail_width(cx),
            0.,
            "ADE View never reserves IDE ProjectSwitcherRail width"
        );
        assert!(
            !s.chrome.read(cx).rail_shown_for(WorkspaceView::Agent),
            "ADE View never shows IDE ProjectSwitcherRail"
        );
    });
    assert!(
        cx.debug_bounds("expand-explorer").is_some(),
        "collapsed ADE sidebar keeps its clean expand toggle button"
    );
    assert!(
        cx.debug_bounds("header-project").is_none(),
        "collapsed ADE sidebar must NEVER render IDE project_context button"
    );
    assert!(
        cx.debug_bounds("project-menu-info").is_none(),
        "collapsed ADE sidebar must NEVER mount IDE project menu"
    );
    assert!(
        cx.debug_bounds("header-livery-strip").is_none(),
        "ADE header must NEVER mount IDE titlebar_livery strip"
    );
    assert!(
        cx.debug_bounds(rail_selector).is_none(),
        "ADE View must NEVER paint IDE ProjectSwitcherRail even when preference is true"
    );

    // 2. Normal Header mode (`hidden_header == false`) in ADE View:
    // Neither collapsed nor expanded sidebar ever leaks IDE project_context.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.experimental.hidden_header = false, cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("expand-explorer").is_some());
    assert!(
        cx.debug_bounds("header-project").is_none(),
        "ADE Header (collapsed) must NEVER render IDE project_context"
    );
    assert!(cx.debug_bounds(rail_selector).is_none());

    command(&view, cx, Command::ToggleExplorer);
    draw(cx);
    assert!(cx.debug_bounds("expand-explorer").is_some());
    assert!(
        cx.debug_bounds("header-project").is_none(),
        "ADE Header (expanded) must NEVER render IDE project_context"
    );

    // 3. IDE-only menu commands and popovers are rejected inside ADE View.
    command(&view, cx, Command::ProjectMenu);
    command(&view, cx, Command::LocationMenu);
    view.update(cx, |s, cx| {
        s.set_popover(Some(Popover::Project), cx);
        assert_eq!(s.chrome.read(cx).popover, None);
        s.set_popover(Some(Popover::Place), cx);
        assert_eq!(s.chrome.read(cx).popover, None);
    });

    // 4. Switching top-level view to IDE View (`WorkspaceView::Files`) restores
    // IDE rail & project_context cleanly; switching back to ADE View clears
    // IDE popover, zeroes rail width, and hides HeaderCoachmarks immediately.
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Files));
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Files);
        assert!(
            s.active_rail_width(cx) > 0.,
            "IDE View activates ProjectSwitcherRail width when preference is enabled"
        );
    });
    assert!(
        cx.debug_bounds(rail_selector).is_some(),
        "IDE View renders ProjectSwitcherRail when preference is enabled"
    );

    // Disable rail in IDE View so `header-project` renders, open IDE ProjectMenu,
    // and verify switching back to ADE View tears it down completely.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.project_switcher_rail = false, cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("header-project").is_some(),
        "IDE View renders header-project when ProjectSwitcherRail is off"
    );
    command(&view, cx, Command::ProjectMenu);
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.chrome.read(cx).popover, Some(Popover::Project));
    });

    // Re-enable rail preference and switch back to ADE View.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.project_switcher_rail = true, cx);
        });
    });
    command(&view, cx, Command::SetWorkspaceView(WorkspaceView::Agent));
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.workspace_view(cx), WorkspaceView::Agent);
        assert_eq!(
            s.chrome.read(cx).popover,
            None,
            "switching IDE -> ADE dismisses open IDE Popover::Project"
        );
        assert_eq!(
            s.active_rail_width(cx),
            0.,
            "switching IDE -> ADE immediately zeroes IDE rail width"
        );
        assert!(
            !s.chrome.read(cx).coachmarks.read(cx).shown(cx),
            "IDE HeaderCoachmarks never shows inside ADE View"
        );
    });
    assert!(cx.debug_bounds("header-project").is_none());
    assert!(cx.debug_bounds(rail_selector).is_none());
}

#[gpui::test]
fn selected_computer_keeps_home_chats_and_flat_path_and_saved_groups(cx: &mut TestAppContext) {
    use crate::features::settings::LeftSidebarLayout;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1240.), px(760.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    view.update(cx, |s, cx| s.prefs.store.update(cx, |p, cx| {
        p.change(|p| p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid, cx)
    }));
    let root = crate::platform::paths::home_dir().join("code").join("site");
    let (home, path, saved, space) = sessions.update(cx, |s, cx| {
        let home = s.add_saved_session_for_test("Weekly report", None);
        let path = s.add_saved_session_for_test("Checkout bug", Some(root.clone()));
        let saved = s.add_saved_session_for_test("Collected", Some(root));
        let space = s.add_space_for_test("Work");
        s.move_for_test(&saved, Some(space.clone()), cx);
        cx.notify();
        (home, path, saved, space)
    });
    cx.run_until_parked();
    draw(cx);
    let mut bounds = |key: String| cx.debug_bounds(Box::leak(key.into_boxed_str())).unwrap();
    let folder = bounds(format!("agent-sidebar-path-local-{path}"));
    let group = bounds(format!("agent-sidebar-heading-{space}"));
    let mut mark = |id: &str| bounds(format!("agent-sidebar-card-mark-{id}"));
    assert!(mark(&home).bottom() < folder.top());
    assert!(folder.bottom() <= mark(&path).top());
    assert!(mark(&path).bottom() < group.top());
    assert!(group.bottom() <= mark(&saved).top());
    assert_eq!(mark(&saved).left(), mark(&path).left());
    assert_eq!(mark(&path).left(), mark(&home).left());
    let first = mark(&home);
    let arrow = cx.debug_bounds("agent-sidebar-group-chevron-home").unwrap();
    let label = cx.debug_bounds("agent-sidebar-group-label-home").unwrap();
    let machine = cx.debug_bounds("agent-sidebar-rail-header-title").unwrap();
    assert_eq!(arrow.center().x, first.center().x);
    assert_eq!(arrow.size.height, px(18.));
    assert_eq!(label.left(), machine.left());
    assert!(cx.debug_bounds("agent-sidebar-group-search").is_none());
    let add = cx.debug_bounds("agent-sidebar-new-group").unwrap();
    let pencil = cx
        .debug_bounds("agent-sidebar-rail-new-wrap-local")
        .unwrap();
    assert_eq!(add.center().x, pencil.center().x);
    assert_eq!(
        cx.debug_bounds("agent-sidebar-settings").unwrap().center().x,
        cx.debug_bounds("agent-sidebar-rail-header-os-local").unwrap().center().x
    );
    let count = cx.debug_bounds("agent-sidebar-group-count-home").unwrap();
    assert!(count.left() >= label.right() && count.left() - label.right() <= px(8.));
    assert!(
        cx.debug_bounds("agent-sidebar-heading-rail-chats-local")
            .unwrap()
            .bottom()
            <= first.top()
    );
    assert!(cx.debug_bounds("agent-sidebar-machine-scope").is_none());

    // A missing or sparse style inherits the same Default grid in both
    // directions. A style switch alone must not move any saved sessions.
    let switch = |cx: &mut VisualTestContext, choice: Option<&str>| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.experimental.workbench_template = choice.map(str::to_owned),
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
    };
    let tile = |cx: &mut VisualTestContext| {
        cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap().size.width
    };
    let path_key: &'static str = Box::leak(format!("agent-sidebar-path-local-{path}").into_boxed_str());
    let width = |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| {
        s.panes.read(cx).explorer().width
    });
    let default_grid = |cx: &mut VisualTestContext| {
        assert_eq!(tile(cx), px(crate::theme::control_compact()));
        assert_eq!(width(cx), 250.);
        assert_eq!(crate::theme::ty().left.content, 13.);
        assert_eq!(
            cx.debug_bounds("launcher-folder").unwrap().size.height,
            px(28.)
        );
    };
    default_grid(cx);
    switch(cx, Some("custom"));
    default_grid(cx);
    assert!(cx.debug_bounds(path_key).is_some());
    assert!(cx.debug_bounds("agent-sidebar-heading-rail-chats-local").is_some());
    switch(cx, None);
    default_grid(cx);
    assert!(cx.debug_bounds(path_key).is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-heading-rail-chats-local")
            .is_some()
    );
    assert!(cx.debug_bounds("agent-sidebar-group-search").is_none());
    command(&view, cx, Command::SearchSessions);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-search").is_some());
}

#[gpui::test]
fn a_grouped_grid_can_restyle_the_launcher_and_machine_type_without_losing_navigation(
    cx: &mut TestAppContext,
) {
    use crate::features::{settings::LeftSidebarLayout, ui_templates::install_for_test};
    use po_ui_templates::{bundle::Bundle, surface::*};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("contrast");
    std::fs::create_dir_all(&path).unwrap();
    let mut bundle = Bundle::parse(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/ui-templates/official/workbench.json"
        )),
        "official",
    )
    .unwrap();
    bundle.id = "contrast".into();
    let grid = bundle.sidebar.get_mut("computer_grid").unwrap();
    let header = grid.machine_header.as_mut().unwrap();
    assert!(header.group_by_path);
    header.title_size_half_px = Some(36);
    header.count_size_half_px = Some(32);
    let button = PlaceButton {
        height_px: 34,
        fill: PlaceFill::Rgba(0x87cdbaff),
        ..Default::default()
    };
    bundle
        .templates
        .get_mut(&Region::Launcher)
        .unwrap()
        .metrics
        .place_button = Some(button);
    std::fs::write(
        path.join("manifest.json"),
        serde_json::to_vec(&bundle).unwrap(),
    )
    .unwrap();
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1280.), px(780.)));
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        install_for_test(cx, folder.path());
    });
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let card = sessions.update(cx, |s, cx| {
        let root = crate::platform::paths::home_dir().join("code").join("site");
        let card = s.add_saved_session_for_test("Keep this chat", Some(root));
        cx.notify();
        card
    });
    let path_key: &'static str =
        Box::leak(format!("agent-sidebar-path-local-{card}").into_boxed_str());
    let mark_key: &'static str =
        Box::leak(format!("agent-sidebar-card-mark-{card}").into_boxed_str());
    let measure = |cx: &mut VisualTestContext, custom: bool| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        let exp = &mut p.experimental;
                        exp.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                        exp.hide_sidebar_session_icons = true;
                        exp.workbench_template = custom.then(|| "contrast".into());
                        exp.left_sidebar_template =
                            custom.then(|| ("contrast".into(), "computer_grid".into()));
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds(path_key).is_some());
        assert_eq!(cx.debug_bounds(mark_key).is_some(), custom);
        let trigger = cx.debug_bounds("launcher-folder").unwrap();
        assert_eq!(trigger.size.height, px(if custom { 34. } else { 28. }));
        let painted = cx.update(|window, _| {
            let center = trigger.center().scale(window.scale_factor());
            let fill: gpui::Background = crate::theme::template_color(0x87cdbaff).into();
            window.painted_quads().iter().any(|quad| {
                quad.background == fill
                    && quad.bounds.contains(&center)
                    && quad.content_mask.bounds.contains(&center)
            })
        });
        assert_eq!(painted, custom);
        assert!(
            cx.debug_bounds("agent-sidebar-rail-header-count-local")
                .is_none(),
            "Machine header omits the chat count"
        );
        cx.debug_bounds("agent-sidebar-rail-header-title")
            .unwrap()
            .size
            .width
    };
    let original = measure(cx, false);
    let larger = measure(cx, true);
    assert!(larger > original);
    let trigger = cx.debug_bounds("launcher-folder").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("place-machine-local").is_some());
    command(&view, cx, Command::Escape);
    assert_eq!(measure(cx, false), original);
}

#[gpui::test]
fn arc_dock_swipes_the_visible_machines_and_preserves_the_draft(cx: &mut TestAppContext) {
    use crate::app::sessions::Machine;
    use crate::features::cloud::{CatalogState, account};
    use crate::features::settings::LeftSidebarLayout;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) = po_client::cloud_access::account::responding_live_account_fixture(
        with_catalog(cloud_project_responder()),
    );
    let layout = |choice, cx: &mut VisualTestContext| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.cloud_workspace = true;
                        p.experimental.left_sidebar_layout = choice;
                    },
                    cx,
                )
            });
        });
        draw(cx);
    };
    layout(LeftSidebarLayout::Arc, cx);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty())
    });
    draw(cx);
    let draft = view.read_with(cx, |s, cx| {
        s.agent.sessions.read(cx).shown().unwrap().to_owned()
    });
    let machine = |cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| s.agent.sessions.read(cx).active_machine())
    };
    let wheel = |cx: &mut VisualTestContext, position, touch_phase, x, y| {
        cx.simulate_event(ScrollWheelEvent {
            position,
            touch_phase,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
        draw(cx);
    };
    use gpui::TouchPhase::{Ended, Moved, Started};
    let list = cx
        .debug_bounds("agent-sidebar-scroll-frame")
        .unwrap()
        .center();
    wheel(cx, list, Started, 0., 0.);
    wheel(cx, list, Moved, -3., -28.);
    wheel(cx, list, Moved, -120., 0.);
    wheel(cx, list, Ended, 0., 0.);
    assert_eq!(
        machine(cx),
        Machine::Local,
        "vertical scrolling stays in the list"
    );
    wheel(cx, list, Started, 0., 0.);
    wheel(cx, list, Moved, -45., 0.);
    wheel(cx, list, Moved, -50., 0.);
    assert_eq!(machine(cx), Machine::cloud("project-a"));
    view.read_with(cx, |s, cx| {
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"))
    });
    wheel(cx, list, Moved, 120., 0.);
    wheel(cx, list, Ended, 0., 0.);
    wheel(cx, list, Moved, 120., 0.);
    assert_eq!(
        machine(cx),
        Machine::cloud("project-a"),
        "no double step on momentum"
    );
    let dock = cx.debug_bounds("agent-sidebar-arc-dock").unwrap().center();
    wheel(cx, dock, Started, 0., 0.);
    wheel(cx, dock, Moved, 100., 0.);
    wheel(cx, dock, Ended, 0., 0.);
    assert_eq!(machine(cx), Machine::Local);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(draft.as_str()));
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
    });
    let tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .unwrap();
    cx.simulate_click(tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(machine(cx), Machine::cloud("project-a"));

    // Give the dock focus in the padding before the first computer.
    let dock = cx.debug_bounds("agent-sidebar-arc-dock").unwrap();
    let gap = point(dock.left() + px(3.), dock.center().y);
    cx.simulate_click(gap, Modifiers::none());
    cx.simulate_keystrokes("left");
    draw(cx);
    assert_eq!(machine(cx), Machine::Local);
    cx.simulate_click(gap, Modifiers::none());
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(machine(cx), Machine::cloud("project-a"));

    layout(LeftSidebarLayout::ComputerGrid, cx);
    assert!(cx.debug_bounds("agent-sidebar-arc-dock").is_none());
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_some());
    wheel(cx, list, Started, 0., 0.);
    wheel(cx, list, Moved, 120., 0.);
    wheel(cx, list, Ended, 0., 0.);
    assert_eq!(
        machine(cx),
        Machine::cloud("project-a"),
        "default layout is unchanged"
    );
}

#[gpui::test]
fn computer_picker_resizes_before_mouse_up_and_reveals_the_selected_machine(
    cx: &mut TestAppContext,
) {
    use crate::app::panes::Side;
    use crate::features::cloud::{CatalogState, account};

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1400.), px(800.)));
    let fallback = cloud_project_responder();
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(std::sync::Arc::new(move |request| {
            if request.path == "/projects/" {
                return Ok(serde_json::json!({"code": 0, "data": [
                    {"id": "project-b", "name": "B", "org_id": "org-personal"}, {"id": "project-c", "name": "C", "org_id": "org-personal"},
                    {"id": "project-d", "name": "D", "org_id": "org-personal"}, {"id": "project-e", "name": "E", "org_id": "org-personal"},
                    {"id": "project-f", "name": "F", "org_id": "org-personal"}, {"id": "project-a", "name": "Z – Linux workspace with a very long computer name", "org_id": "org-personal"}
                ]}));
            }
            fallback(request)
        }));
    let panes = view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = Default::default();
                },
                cx,
            )
        });
        s.panes.clone()
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(
        &view,
        cx,
        "six cloud computers",
        &|s, cx| matches!(&s.cloud.read(cx).catalog.read(cx).state, CatalogState::Ready(v) if v.len() == 6),
    );
    let resize = |width: f32, cx: &mut VisualTestContext| {
        panes.update(cx, |p, cx| {
            p.begin_drag(Side::Start, point(px(p.explorer().width), px(100.)), cx);
            p.move_drag(point(px(width), px(100.)), cx);
        });
        draw(cx);
    };
    let release = |cx: &mut VisualTestContext| {
        panes.update(cx, |p, cx| {
            p.end_drag(true, cx);
        });
        draw(cx);
    };
    let more = "agent-sidebar-grid-more";
    let last = "agent-sidebar-grid-machine-project-a";
    resize(380., cx);
    release(cx);
    let local = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    assert!(cx.debug_bounds(last).is_some() && cx.debug_bounds(more).is_none());
    // In the old 2–4px compression band, move a complete tile into the menu.
    // Even while dragging, the distance between controls never changes.
    let edge = f32::from(local.size.width);
    let threshold =
        f32::from(local.left()) + edge * 8. + 7. * 4. + crate::theme::metric::TITLEBAR_CONTENT_END;
    for delta in [-1., 0., -6., 3., -2.] {
        resize(threshold + delta, cx);
        let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
        let prev = if delta < 0. {
            assert!(cx.debug_bounds(last).is_none());
            cx.debug_bounds(more).expect("whole-tile overflow")
        } else {
            assert!(cx.debug_bounds(more).is_none());
            cx.debug_bounds(last).expect("exact fit")
        };
        assert_eq!(add.left() - prev.right(), px(4.));
        assert_eq!(
            local,
            cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap()
        );
        release(cx);
    }
    resize(220., cx);
    assert!(cx.debug_bounds(last).is_none());
    assert_eq!(
        cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap(),
        local
    );
    let button = cx.debug_bounds(more).expect("overflow before mouse up");
    let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
    assert!(button.right() <= add.left() && add.right() <= px(220.));
    release(cx);
    cx.simulate_click(button.center(), Modifiers::none());
    draw(cx);
    let choice = cx.debug_bounds("agent-sidebar-overflow-project-a").unwrap();
    cx.simulate_click(choice.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds(last).unwrap().right() <= button.left());
    assert!(
        cx.debug_bounds("agent-sidebar-overflow-project-a")
            .is_none()
    );
    let mark = cx
        .debug_bounds("agent-sidebar-rail-header-os-project-a")
        .unwrap();
    let name = cx.debug_bounds("agent-sidebar-rail-header-title").unwrap();
    let menu = cx
        .debug_bounds("agent-sidebar-rail-more-wrap-project-a")
        .unwrap();
    let new_chat = cx
        .debug_bounds("agent-sidebar-rail-new-wrap-project-a")
        .unwrap();
    assert!(mark.right() < name.left() && name.size.width > px(0.));
    assert!(name.right() <= menu.left() && menu.right() <= new_chat.left());
    assert!(new_chat.right() <= px(220.));
    resize(380., cx);
    assert!(cx.debug_bounds(last).is_some() && cx.debug_bounds(more).is_none());
    release(cx);

    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout =
                        crate::features::settings::LeftSidebarLayout::Arc
                },
                cx,
            );
        })
    });
    cx.run_until_parked();
    draw(cx);
    let first = cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap();
    for width in [220., 236., 247., 380.] {
        resize(width, cx);
        assert_eq!(
            cx.debug_bounds("agent-sidebar-grid-machine-local").unwrap(),
            first
        );
        let next = cx
            .debug_bounds("agent-sidebar-grid-machine-project-b")
            .unwrap();
        assert_eq!(next.left() - first.right(), px(4.));
        assert_eq!(next.size, first.size);
        let add = cx.debug_bounds("agent-sidebar-grid-add").unwrap();
        let active = cx.debug_bounds(last).expect("active always visible");
        assert!(
            active.right() <= add.left() && add.right() <= px(width),
            "width {width}, active {active:?}, add {add:?}"
        );
        if width == 220. {
            assert!(cx.debug_bounds(more).is_some());
        }
        let preceding = cx.debug_bounds(more).unwrap_or(active);
        assert_eq!(add.left() - preceding.right(), px(4.));
        assert_eq!(add.size, first.size);
        release(cx);
    }
}

#[gpui::test]
fn computer_grid_tile_click_switches_chat_and_right_computer_atomically(
    cx: &mut TestAppContext,
) {
    use crate::app::sessions::Machine;
    use crate::features::cloud::{CatalogState, account};
    use crate::features::settings::LeftSidebarLayout;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    let local_draft = view.read_with(cx, |s, cx| {
        s.agent.sessions.read(cx).shown().unwrap().to_owned()
    });
    // Initially on This Mac.
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.sessions.read(cx).active_machine(), Machine::Local);
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
    });
    assert!(cx.debug_bounds("toggle-right-sidebar-local").is_some());

    let local_os = cx.debug_bounds("agent-sidebar-rail-header-os-local").unwrap();
    // 1. Clicking the Cloud Computer tile in ComputerGrid switches left list,
    //    center Chat, AND right computer badge/context together.
    let cloud_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .expect("Cloud Computer tile in ComputerGrid");
    cx.simulate_click(cloud_tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-rail-header-project-a").is_some(),
        "left sidebar header switches to clicked Cloud Computer"
    );
    let cloud_os = cx
        .debug_bounds("agent-sidebar-rail-header-os-project-a")
        .unwrap();
    assert_eq!(cloud_os.center().x, local_os.center().x);
    let header_title = cx.debug_bounds("agent-sidebar-rail-header-title").unwrap();
    assert!(cloud_os.right() < header_title.left());
    if let Some(empty_row) = cx.debug_bounds("agent-sidebar-machine-empty-project-a") {
        // In ComputerGrid, Empty aligns flush-left with the selected computer
        // header (empty_row includes SIDEBAR_ROW_CONTENT_LEFT inner padding).
        let empty_text_x = empty_row.origin.x + px(crate::theme::metric::SIDEBAR_ROW_CONTENT_LEFT);
        assert!(
            (empty_text_x - header_title.origin.x).abs() <= px(1.),
            "ComputerGrid Empty must align flush-left with computer header (no extra tab indent): header={header_title:?} empty={empty_row:?}"
        );
    }
    view.read_with(cx, |s, cx| {
        assert_ne!(
            s.agent.sessions.read(cx).shown(),
            Some(local_draft.as_str())
        );
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::cloud("project-a"),
            "center Chat switches to clicked Cloud Computer"
        );
        assert_eq!(
            s.sidebar.read(cx).hosted_project(cx),
            Some("project-a"),
            "right Computer context switches to clicked Cloud Computer"
        );
    });
    assert!(
        cx.debug_bounds("toggle-right-sidebar-cloud").is_some(),
        "top-right Computer badge switches to Cloud emblem"
    );

    // 2. Clicking This Mac tile in ComputerGrid switches ALL THREE back cleanly.
    let local_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-local")
        .expect("This Mac tile in ComputerGrid");
    cx.simulate_click(local_tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-rail-header-local").is_some(),
        "left sidebar header switches back to This Mac"
    );
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(local_draft.as_str())
        );
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "center Chat switches back to This Mac"
        );
        assert_eq!(
            s.sidebar.read(cx).hosted_project(cx),
            None,
            "right Computer context switches back to This Mac"
        );
    });
    assert!(
        cx.debug_bounds("toggle-right-sidebar-local").is_some(),
        "top-right Computer badge switches back to Local emblem"
    );

    // Highlight does not activate a workspace. Release, not the key press,
    // commits the switch without opening the drawer.
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.simulate_keystrokes("alt-s");
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open(), "cycling must not open Home");
        assert_eq!(s.agent.overview.selected, Some(Machine::cloud("project-a")));
        assert_eq!(s.agent.sessions.read(cx).active_machine(), Machine::Local);
        assert!(!s.panes.read(cx).right().open);
    });
    cx.simulate_modifiers_change(Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open());
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::cloud("project-a")
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"));
        assert!(!s.panes.read(cx).right().open);
    });
}

#[gpui::test]
fn creating_cloud_machine_shows_loading_and_blocks_entry_in_grid_rail_and_sidebar(
    cx: &mut TestAppContext,
) {
    use crate::app::sessions::Machine;
    use crate::features::cloud::{CatalogState, CreatingCloudMachine, account};
    use crate::features::settings::LeftSidebarLayout;
    use crate::ui::components::ComputerShape;

    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(cloud_project_responder()));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.cloud_workspace = true;
                    p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                },
                cx,
            )
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });
    draw(cx);

    // 1. Before `create_project` returns a project id, a creating placeholder
    //    appears in ComputerGrid as a 32×32 square (never a stretched rectangle)
    //    with a corner spinner badge; clicking it immediately opens the live
    //    boot status dialog without entering the machine.
    view.update(cx, |s, cx| {
        let catalog = s.cloud.read(cx).catalog.clone();
        catalog.update(cx, |c, cx| {
            c.set_creating(
                CreatingCloudMachine {
                    attempt: 1,
                    project_id: None,
                    name: "Lamp".into(),
                    shape: ComputerShape::IMacG4,
                    color: 0x059669,
                },
                cx,
            );
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-creating-__creating__")
            .is_some(),
        "placeholder creating spinner disc renders on the square in ComputerGrid"
    );
    let placeholder_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-__creating__")
        .expect("placeholder creating square renders in ComputerGrid");
    let edge = px(crate::theme::control_compact());
    assert_eq!(placeholder_tile.size, size(edge, edge));
    cx.simulate_click(placeholder_tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating square must not enter the creating machine"
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
        assert_eq!(
            s.top_dialog(cx).as_deref(),
            Some("NewCloudMachine"),
            "clicking creating square immediately pops open its live status dialog"
        );
    });
    assert!(
        cx.debug_bounds("ade-new-machine-boot-steps").is_some(),
        "status popup shows the live boot progress steps"
    );
    let keep_working = cx
        .debug_bounds("ade-new-machine-keep-working")
        .expect("Keep working button in creating status popup");
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.top_dialog(cx), None, "Keep working dismisses status popup");
    });

    // 2. Once `create_project` binds to `project-a`, it stays a 32×32 square in
    //    Grid View and opens the live status dialog (without entering the machine)
    //    across Grid View, Default Tree, MachineSections, Rail View, and Place Menu.
    view.update(cx, |s, cx| {
        let catalog = s.cloud.read(cx).catalog.clone();
        catalog.update(cx, |c, cx| {
            c.set_creating_project_id(1, "project-a".into(), cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-creating-project-a")
            .is_some(),
        "creating LED renders on bound Cloud Machine in ComputerGrid"
    );
    assert!(cx.debug_bounds("agent-sidebar-attention-grid-project-a").is_none(),
        "provisioning must not signal an unread chat");
    let grid_creating_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .expect("bound creating square in ComputerGrid");
    assert_eq!(grid_creating_tile.size, placeholder_tile.size);
    cx.simulate_click(grid_creating_tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating machine in ComputerGrid must not enter it"
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
        assert_eq!(
            s.top_dialog(cx).as_deref(),
            Some("NewCloudMachine"),
            "clicking bound creating square pops open its live status dialog"
        );
    });
    let keep_working = cx.debug_bounds("ade-new-machine-keep-working").unwrap();
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // Default Tree sidebar view: shows creating heading + badge, clicking pops status dialog.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::Tree,
                cx,
            )
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-creating-badge-project-a")
            .is_some(),
        "Default sidebar renders creating badge"
    );
    let tree_creating = cx
        .debug_bounds("agent-sidebar-creating-project-a")
        .expect("Default sidebar renders creating machine heading");
    cx.simulate_click(tree_creating.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating machine in Default sidebar must not enter it"
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
        assert_eq!(
            s.top_dialog(cx).as_deref(),
            Some("NewCloudMachine"),
            "clicking creating machine in Default sidebar pops open status dialog"
        );
    });
    let keep_working = cx.debug_bounds("ade-new-machine-keep-working").unwrap();
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // MachineSections sidebar view: shows creating heading + badge, clicking pops status dialog.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::MachineSections,
                cx,
            )
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-creating-badge-project-a")
            .is_some(),
        "MachineSections sidebar renders creating badge"
    );
    let section_creating = cx
        .debug_bounds("agent-sidebar-creating-project-a")
        .expect("MachineSections sidebar renders creating machine heading");
    cx.simulate_click(section_creating.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating machine in MachineSections sidebar must not enter it"
        );
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
    });
    let keep_working = cx.debug_bounds("ade-new-machine-keep-working").unwrap();
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // ComputerRail view: shows creating corner spinner disc, clicking pops status dialog.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerRail,
                cx,
            )
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-rail-creating-project-a")
            .is_some(),
        "ComputerRail renders creating spinner disc"
    );
    let rail_creating = cx
        .debug_bounds("agent-sidebar-rail-machine-project-a")
        .expect("ComputerRail renders creating machine tile");
    cx.simulate_click(rail_creating.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating machine in ComputerRail must not enter it"
        );
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
    });
    let keep_working = cx.debug_bounds("ade-new-machine-keep-working").unwrap();
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // Place menu: clicking creating cloud machine row closes menu and pops status dialog.
    let trigger = cx.debug_bounds("launcher-folder").expect("place trigger");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let place_creating = cx
        .debug_bounds("place-cloud-project:project-a")
        .expect("creating machine listed in place menu");
    cx.simulate_click(place_creating.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::Local,
            "clicking creating machine in Place Menu must not enter it"
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), None);
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
    });
    let keep_working = cx.debug_bounds("ade-new-machine-keep-working").unwrap();
    cx.simulate_click(keep_working.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);

    // 3. Once provisioning finishes (`clear_creating`), the creating state
    //    clears and the machine becomes normally clickable in ComputerGrid.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid,
                cx,
            )
        });
        let catalog = s.cloud.read(cx).catalog.clone();
        catalog.update(cx, |c, cx| {
            c.clear_creating(1, cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-creating-project-a")
            .is_none(),
        "creating badge disappears once machine finishes provisioning"
    );
    let ready_tile = cx
        .debug_bounds("agent-sidebar-grid-machine-project-a")
        .expect("ready Cloud Machine tile in ComputerGrid");
    cx.simulate_click(ready_tile.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).active_machine(),
            Machine::cloud("project-a"),
            "once Live, clicking Cloud Machine enters it normally"
        );
        assert_eq!(s.sidebar.read(cx).hosted_project(cx), Some("project-a"));
    });
}

/// A Cloud Machine's look is saved in the cloud even when saving fails at
/// first: a look kept only on this computer is sent once the list arrives, a
/// refused save is logged and retried, and a newer pick goes out the same way.
#[gpui::test]
fn cloud_machine_look_reaches_the_cloud_through_failures(cx: &mut TestAppContext) {
    use po_client::cloud_access::account::model::ApiRequest;
    use crate::features::cloud::{CatalogState, account};
    use crate::ui::components::{COMPUTER_COLORS, ComputerIdentity};
    use std::sync::{Arc, Mutex};

    const ID: &str = "project-look-sync";
    let saves: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    let saves_r = saves.clone();
    let base = cloud_project_responder();
    let responder = Arc::new(move |request: &ApiRequest| {
        let method = request.method.as_str();
        let path = request.path.as_str();
        if method == "GET" && (path == "/projects/" || path == "/projects") {
            return Ok(serde_json::json!({"code": 0, "data": [{
                "id": ID, "name": "Look", "org_id": "org-personal",
                "updated_at": "2026-10-02T00:00:00Z",
                "capabilities": ["project.settings.manage"]
            }]}));
        }
        if method == "PUT" && path == format!("/projects/{ID}") {
            let body = request.body.clone().unwrap_or_default();
            let mut saves = saves_r.lock().unwrap();
            saves.push(body["appearance"].clone());
            // The first save fails the way a missing column grant did.
            if saves.len() == 1 {
                return Err(po_client::cloud_access::account::Error::Http(400));
            }
            return Ok(serde_json::json!({"code": 0, "data": {
                "id": ID, "name": "Look", "appearance": body["appearance"]
            }}));
        }
        base(request)
    }) as po_client::cloud_access::account::Responder;
    let colors_sent = |saves: &Arc<Mutex<Vec<serde_json::Value>>>| -> Vec<String> {
        saves
            .lock()
            .unwrap()
            .iter()
            .map(|a| a["color"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let rose = COMPUTER_COLORS[5];
    let teal = COMPUTER_COLORS[7];

    let (view, cx) = setup_agent_view(cx);
    // A look chosen while the cloud could not keep it: only on this computer.
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.set_computer_identity_local(
                ID.into(),
                ComputerIdentity {
                    color: rose,
                    ..ComputerIdentity::cloud_deterministic(ID)
                },
                cx,
            );
        });
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "first save attempted", &|s, cx| {
        matches!(
            s.cloud.read(cx).catalog.read(cx).state,
            CatalogState::Ready(_)
        ) && !saves.lock().unwrap().is_empty()
    });
    assert_eq!(colors_sent(&saves), ["#9C616E"], "the local look is sent");
    let unsynced = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            s.agent
                .sessions
                .read(cx)
                .library()
                .unsynced_appearances()
                .any(|id| id == ID)
        })
    };
    assert!(unsynced(&view, cx), "a refused save stays queued");
    // A new Cloud list while the retry waits sends nothing more.
    view.update(cx, |s, cx| {
        let entries = s.cloud.read(cx).catalog.read(cx).projects().to_vec();
        s.agent
            .sessions
            .update(cx, |sessions, cx| sessions.sync_cloud_appearances(&entries, cx));
    });
    cx.run_until_parked();
    assert_eq!(colors_sent(&saves), ["#9C616E"], "the retry waits its turn");
    let failures: Vec<_> = crate::platform::diagnostics::recorded("[cloud-appearance] save failed")
        .into_iter()
        .filter(|l| l["fields"]["project_id"] == ID)
        .collect();
    assert_eq!(failures.len(), 1, "the failure reaches main.log");
    assert_eq!(failures[0]["fields"]["status"], 400);
    assert_eq!(failures[0]["fields"]["retrying"], true);
    view.read_with(cx, |s, cx| {
        let identities = s
            .agent
            .sessions
            .read(cx)
            .library()
            .resolve_computer_identities(&[ID]);
        assert_eq!(identities[ID].color, rose, "the pick still shows meanwhile");
    });

    // The retry comes due and the cloud takes it.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    settle_cloud(&view, cx, "retried save accepted", &|_, _| {
        saves.lock().unwrap().len() == 2
    });
    cx.run_until_parked();
    assert_eq!(colors_sent(&saves), ["#9C616E", "#9C616E"]);
    assert!(!unsynced(&view, cx), "an accepted look leaves the queue");
    view.read_with(cx, |s, cx| {
        let catalog = s.cloud.read(cx).catalog.read(cx);
        let entry = catalog.projects().iter().find(|e| e.id == ID).unwrap();
        assert_eq!(
            entry.appearance.as_ref().and_then(|a| a.color.as_deref()),
            Some("#9C616E")
        );
    });

    // A new pick goes straight out.
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let mut identity = sessions.library().resolve_computer_identities(&[ID])[ID].clone();
            identity.color = teal;
            sessions.set_computer_identity(ID.into(), identity, cx);
        });
    });
    settle_cloud(&view, cx, "new pick saved", &|_, _| {
        saves.lock().unwrap().len() == 3
    });
    cx.run_until_parked();
    assert_eq!(colors_sent(&saves)[2], "#5C8A8A");
    assert!(!unsynced(&view, cx));
}

/// A new package id and view id, not known to LeftSidebarLayout. Position,
/// height, action order and reload all go through real GPUI layout.
#[gpui::test]
fn sidebar_template_reloads_a_whole_view_and_preserves_sessions(cx: &mut TestAppContext) {
    use crate::features::{
        settings::{LeftSidebarLayout, Page},
        ui_templates,
    };
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1280.), px(780.)));
    let root = tempfile::tempdir().unwrap();
    // The watcher installs bundled styles in the parent of ui-templates.
    // Keep that parent private too, even with both watchers running together.
    let packages = root.path().join("ui-templates");
    let package = packages.join("roomy");
    let views = package.join("agent_sidebar");
    std::fs::create_dir_all(&views).unwrap();
    std::fs::write(
        package.join("manifest.json"),
        r#"{"schema_version":1,"target":"agent_sidebar","id":"roomy","views":["focus"]}"#,
    )
    .unwrap();
    let file = views.join("focus.json");
    let mut data = serde_json::json!({
        "layout":{"kind":"column","children":[
            {"kind":"machine_header"},{"kind":"search_box"},{"kind":"chat_list"},
            {"kind":"computer_grid","gap_px":8},{"kind":"account_footer"}
        ]},
        "source":"selected_machine", "rows":"single_line",
        "machine_header":{"height_px":40,"trailing_gap_px":8,"after_title":[],"trailing":["new_chat","more"]}
    });
    std::fs::write(&file, data.to_string()).unwrap();
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let card = sessions.update_in(cx, |s, w, cx| {
        let id = s.add_saved_session_for_test("Keep this session", None);
        s.show_for_test(&id, w, cx);
        id
    });
    let templates = view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                    p.experimental.left_sidebar_template = Some(("roomy".into(), "focus".into()));
                },
                cx,
            )
        });
        ui_templates::global(cx)
    });
    templates.update(cx, |s, cx| s.watch_directory(packages, cx));
    let reload = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        draw(cx);
    };
    reload(cx);
    let height = |cx: &mut VisualTestContext| {
        cx.debug_bounds("agent-sidebar-rail-header-local")
            .unwrap()
            .size
            .height
    };
    assert_eq!(height(cx), px(40.));
    assert_eq!(
        cx.debug_bounds("agent-sidebar-grid-machine-local")
            .unwrap()
            .size
            .width,
        px(32.)
    );
    let grid = cx.debug_bounds("agent-sidebar-computer-grid").unwrap();
    let list = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    assert!(grid.top() >= list.bottom() - px(0.5));
    let more = cx
        .debug_bounds("agent-sidebar-rail-more-wrap-local")
        .unwrap();
    let new_chat = cx
        .debug_bounds("agent-sidebar-rail-new-wrap-local")
        .unwrap();
    assert_eq!(more.left() - new_chat.right(), px(8.));
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card.clone())
    );

    std::fs::write(&file, "{").unwrap();
    reload(cx);
    assert_eq!(height(cx), px(40.));
    assert!(templates.read_with(cx, |store, _| store.diagnostic().is_some()));
    data["machine_header"]["height_px"] = 42.into();
    std::fs::write(&file, data.to_string()).unwrap();
    reload(cx);
    assert_eq!(height(cx), px(42.));
    assert!(templates.read_with(cx, |store, _| store.diagnostic().is_none()));
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card.clone())
    );

    let more = cx
        .debug_bounds("agent-sidebar-rail-more-wrap-local")
        .unwrap();
    cx.simulate_click(more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-inspect-settings").is_some());
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    let new_chat = cx
        .debug_bounds("agent-sidebar-rail-new-wrap-local")
        .unwrap();
    cx.simulate_click(new_chat.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_ne!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card)
    );
    assert!(sessions.read_with(cx, |s, _| s.card_for_test("Keep this session").is_some()));
    std::fs::remove_dir_all(&package).unwrap();
    reload(cx);
    assert_eq!(height(cx), px(32.));
    let grid = cx.debug_bounds("agent-sidebar-computer-grid").unwrap();
    assert!(grid.bottom() <= cx.debug_bounds("agent-sidebar-scroll-frame").unwrap().top());

    // Even when a selected pack has gone missing, recovery lives in Settings.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    let rail = sidebar_setting(cx, "experimental-left-sidebar-layout-computer-rail");
    cx.simulate_click(rail.center(), Modifiers::none());
    cx.run_until_parked();
    super::appearance_settings::click_appearance(cx, "appearance-done");
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let state = &s.prefs.store.read(cx).state.experimental;
        assert!(state.left_sidebar_template.is_none());
        assert_eq!(state.left_sidebar_layout, LeftSidebarLayout::ComputerRail);
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_none());
}

#[gpui::test]
fn sidebar_template_reorders_native_styled_text_without_replacing_controls(
    cx: &mut TestAppContext,
) {
    use crate::features::ui_templates;
    use gpui_kit::{Styled, base::StyledExt};
    use po_ui_templates::sidebar::{self as sdk, SelectedMachine, SingleLine};
    use std::fs;

    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1280.), px(780.)));
    let root = tempfile::tempdir().unwrap();
    let packages = root.path().join("ui-templates");
    let dir = packages.join("night/agent_sidebar");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.parent().unwrap().join("manifest.json"),
        r#"{"schema_version":1,"target":"agent_sidebar","id":"night","views":["express"]}"#,
    )
    .unwrap();
    image::RgbImage::from_pixel(16, 32, image::Rgb([15u8, 20, 35]))
        .save(dir.join("wallpaper.jpg"))
        .unwrap();
    let publish = |flip: bool| {
        let label = sdk::text("Title").text_size(px(22.)).font_bold();
        let number = sdk::text("07").size_10().rounded_full().border_2();
        let row = sdk::stack()
            .flex_row()
            .items_center()
            .justify_between()
            .px_4()
            .py_3();
        let row = if flip {
            row.child(number).child(label)
        } else {
            row.child(label).child(number)
        };
        let template = sdk::sidebar()
            .child(sdk::wallpaper("wallpaper.jpg").size_full())
            .child(row)
            .child(sdk::machine_header())
            .child(sdk::search_box())
            .child(sdk::chat_list(SelectedMachine, SingleLine).flex_1())
            .child(sdk::computer_grid())
            .child(sdk::account_footer())
            .export()
            .unwrap();
        fs::write(
            dir.join("express.json"),
            serde_json::to_vec(&template).unwrap(),
        )
        .unwrap();
    };
    publish(false);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.left_sidebar_template = Some(("night".into(), "express".into()));
                },
                cx,
            )
        });
        ui_templates::global(cx).update(cx, |t, cx| t.watch_directory(packages, cx));
    });
    for flip in [false, true] {
        if flip {
            publish(true);
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        draw(cx);
        let number = cx.debug_bounds("template-label-07").unwrap();
        let label = cx.debug_bounds("template-label-Title").unwrap();
        let header = cx.debug_bounds("agent-sidebar-rail-header-local").unwrap();
        assert_eq!(number.size, size(px(40.), px(40.)));
        assert_eq!(number.left() < label.left(), flip);
        assert!(number.bottom() <= header.top());
        assert_eq!(
            cx.debug_bounds("agent-sidebar-wallpaper").unwrap().size,
            cx.debug_bounds("agent-sidebar").unwrap().size
        );
    }
    let more = cx
        .debug_bounds("agent-sidebar-rail-more-wrap-local")
        .unwrap();
    cx.simulate_click(more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-inspect-settings").is_some());
}

fn wear_panel_style(view: &Entity<Shell>, cx: &mut VisualTestContext, name: Option<&str>) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.workbench_template = name.map(str::to_owned), cx)
        })
    });
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn community_panel_keeps_its_tab_across_reload_and_removal(cx: &mut TestAppContext) {
    use crate::features::{
        agent_bench::{ItemKind, RetainedItem},
        ui_templates::install_for_test,
    };
    use po_ui_templates::{bundle::Bundle, surface::*};
    let tmp = tempfile::tempdir().unwrap();
    let empty = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("desk");
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = Bundle {
        id: "desk".into(),
        schema_version: 2,
        ..Default::default()
    };
    b.panels.insert(
        "time".into(),
        panel()
            .child(local_time())
            .child(toggle_details())
            .child(details().child(running_count()).child(waiting_count()))
            .child(new_chat_button())
            .export(Region::Panel)
            .unwrap(),
    );
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        install_for_test(cx, tmp.path())
    });
    cx.run_until_parked();
    draw(cx);
    let (wb, launcher, sessions) = view.read_with(cx, |s, _| {
        (
            s.agent.bench.clone(),
            s.agent.launcher.clone(),
            s.agent.sessions.clone(),
        )
    });
    let tab = wb.read_with(cx, |w, cx| w.global_tabs(cx)[0].clone());
    assert!(cx.debug_bounds("launcher-panel-picker").is_none());
    wear_panel_style(&view, cx, Some("desk"));
    assert!(cx.debug_bounds("launcher-panel-picker").is_some());
    wear_panel_style(&view, cx, None);
    assert!(cx.debug_bounds("launcher-panel-picker").is_none());
    // A click from a menu that was open before switching must not replace the draft.
    launcher.update_in(cx, |l, w, cx| {
        l.open_panel(tab.group.unwrap(), tab.tab, "desk", "time", w, cx)
    });
    assert!(wb.read_with(cx, |b, _| b.active_blank_launcher().is_some()));
    wear_panel_style(&view, cx, Some("desk"));
    view.update_in(cx, |_, window, cx| {
        launcher.update(cx, |l, cx| {
            l.open_panel(tab.group.unwrap(), tab.tab, "desk", "time", window, cx)
        })
    });
    cx.run_until_parked();
    draw(cx);
    let saved = wb.read_with(cx, |w, cx| w.global_tabs(cx)[0].clone());
    assert_eq!(saved.kind, Some(ItemKind::Panel));
    assert!(
        matches!(&saved.retained,Some(RetainedItem::Panel{panel,instance,..}) if panel=="time"&&!instance.is_empty())
    );
    assert_eq!(sessions.read_with(cx, |s, _| s.rows_for_test()).len(), 1);
    assert!(cx.debug_bounds("panel-Clock").is_some());
    assert!(cx.debug_bounds("panel-RunningCount").is_none());
    let point = cx.debug_bounds("panel-toggle").unwrap().center();
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("panel-RunningCount").is_some());
    cx.update(|_, cx| install_for_test(cx, empty.path()));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("panel-missing").is_some());
    cx.update(|_, cx| install_for_test(cx, tmp.path()));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("panel-WaitingCount").is_some());
    assert_eq!(
        wb.read_with(cx, |w, cx| w.global_tabs(cx)[0].retained.clone()),
        saved.retained
    );
    let card = sessions.read_with(cx, |s, _| s.shown().unwrap().to_owned());
    let point = cx.debug_bounds("panel-open-chat").unwrap().center();
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(wb.read_with(cx, |w, _| w.active_blank_launcher().is_some()));
    assert_eq!(sessions.read_with(cx, |s, _| s.rows_for_test()).len(), 1);

    // A stale menu cannot consume a draft that was typed after it opened.
    let (group, draft) = wb.read_with(cx, |s, _| s.active_blank_launcher().unwrap());
    wb.update_in(cx, |s, w, cx| s.focus_active(w, cx));
    cx.simulate_input("unfinished");
    launcher.update_in(cx, |s, w, cx| {
        s.open_panel(group, draft, "desk", "time", w, cx)
    });
    assert_eq!(
        wb.read_with(cx, |s, _| s.active_blank_launcher()),
        Some((group, draft))
    );
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    cx.run_until_parked();
    draw(cx);
    let shown = wb.read_with(cx, |w, cx| {
        w.global_tabs(cx)
            .into_iter()
            .find(|t| t.tab == tab.tab)
            .unwrap()
    });
    let group = shown.group.unwrap();
    let name = Box::leak(format!("workbench-pane-name-{group}").into_boxed_str());
    let point = cx.debug_bounds(name).unwrap().center();
    cx.simulate_mouse_move(point, None, Modifiers::none());
    draw(cx);
    let close = Box::leak(format!("workbench-pane-close-{group}").into_boxed_str());
    let point = cx
        .debug_bounds(close)
        .expect("panel offers to close")
        .center();
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(wb.read_with(cx, |w, cx| {
        w.global_tabs(cx).iter().all(|t| t.tab != tab.tab)
    }));
    assert!(sessions.read_with(cx, |s, _| s.rows_for_test()).is_empty());
}

#[gpui::test]
fn theme_changes_leave_a_chat_a_terminal_and_a_poster_in_their_own_panes(cx: &mut TestAppContext) {
    use crate::features::{
        agent_bench::{AgentBenchEvent, Edge, ItemKind, RetainedItem},
        terminal::{TerminalItem, TerminalView},
        ui_templates::install_for_test,
    };
    use crate::platform::terminal::Terminal;
    use po_ui_templates::{bundle::Bundle, surface::*};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("desk");
    std::fs::create_dir_all(&path).unwrap();
    let mut bundle = Bundle {
        id: "desk".into(),
        schema_version: 2,
        ..Default::default()
    };
    bundle.panels.insert(
        "poster".into(),
        panel()
            .child(text("My own page"))
            .export(Region::Panel)
            .unwrap(),
    );
    bundle.templates.insert(
        Region::PaneHeader,
        header_actions()
            .child(split_down())
            .child(split_right())
            .child(close_pane())
            .export(Region::PaneHeader)
            .unwrap(),
    );
    std::fs::write(
        path.join("manifest.json"),
        serde_json::to_vec(&bundle).unwrap(),
    )
    .unwrap();
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1600.), px(1040.)));
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        install_for_test(cx, folder.path());
    });
    let (bench, launcher, sessions) = view.read_with(cx, |s, _| {
        (
            s.agent.bench.clone(),
            s.agent.launcher.clone(),
            s.agent.sessions.clone(),
        )
    });
    let card = sessions.update_in(cx, |s, window, cx| {
        let card = s.add_saved_session_for_test("Keep this chat", None);
        s.show_for_test(&card, window, cx);
        card
    });
    cx.run_until_parked();
    draw(cx);
    let chat = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let split = |cx: &mut VisualTestContext, tab, edge| {
        bench.update(cx, |_, cx| cx.emit(AgentBenchEvent::Split { tab, edge }));
        cx.run_until_parked();
        draw(cx);
        bench.read_with(cx, |w, _| w.active_blank_launcher().expect("new pane"))
    };
    let (g, term) = split(cx, chat, Edge::Right);
    let terminal = view.update_in(cx, |_, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, false, w, cx));
        let item = TerminalItem::of(terminal.clone(), "repo".into(), None);
        bench.update(cx, |b, cx| {
            b.place(g, Some(term), std::rc::Rc::new(item), cx).unwrap()
        });
        terminal.downgrade()
    });
    cx.run_until_parked();
    draw(cx);
    let (g, poster) = split(cx, term, Edge::Bottom);
    wear_panel_style(&view, cx, Some("desk"));
    launcher.update_in(cx, |s, w, cx| {
        s.open_panel(g, poster, "desk", "poster", w, cx)
    });
    cx.run_until_parked();
    draw(cx);
    let original = bench.read_with(cx, |b, _| b.shown_panes().unwrap());
    let ids = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(ids.len(), 3);
    let selector = |name: &str| -> &'static str {
        Box::leak(format!("workbench-{name}-{g}").into_boxed_str())
    };
    for choice in [Some("desk"), None] {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.experimental.workbench_template = choice.map(str::to_owned),
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
        let center = cx.debug_bounds(selector("group-content")).unwrap().center();
        cx.simulate_mouse_move(center, None, Modifiers::none());
        draw(cx);
        let down = cx.debug_bounds(selector("pane-split-down")).unwrap();
        let right = cx.debug_bounds(selector("pane-split-right")).unwrap();
        assert_eq!(down.left() < right.left(), choice.is_some());
        assert!(cx.debug_bounds("panel-Text").is_some());
        assert!(terminal.upgrade().is_some());
        assert_eq!(sessions.read_with(cx, |s, _| s.tabs_for_test(&card)), ids);
        bench.read_with(cx,|b,cx|{
            assert!(b.shown_panes().unwrap().same(&original));
            let tabs=b.global_tabs(cx);
            assert!(tabs.iter().any(|t|t.tab==chat &&matches!(t.retained,Some(RetainedItem::Chat{..}))));
            assert!(tabs.iter().any(|t|t.tab==term &&t.kind==Some(ItemKind::Terminal)));
            assert!(tabs.iter().any(|t|t.tab==poster &&t.kind==Some(ItemKind::Panel)));
        });
    }
}

#[gpui::test]
fn afterglow_more_does_not_activate_the_reordered_chat_card(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        crate::features::ui_templates::install_afterglow(cx);
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.workbench_template = Some("afterglow".into()),
                cx,
            )
        })
    });
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let id = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Saved target", None);
        cx.notify();
        id
    });
    cx.run_until_parked();
    draw(cx);
    let row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    let more = cx
        .debug_bounds(Box::leak(
            format!("agent-template-more-{id}").into_boxed_str(),
        ))
        .unwrap();
    assert!(more.left() > row.center().x);
    cx.simulate_click(more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(!sessions.read_with(cx, |s, _| s.is_open_for_test(&id)));
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(sessions.read_with(cx, |s, _| s.is_open_for_test(&id)));
}

#[gpui::test]
fn afterglow_plus_creates_a_sibling_without_replacing_the_active_terminal(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1200.), px(760.)));
    cx.run_until_parked();
    draw(cx);
    let sidebar = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let workbench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let tab = workbench.read_with(cx, |w, cx| w.global_tabs(cx)[0].clone());
    view.update_in(cx, |_, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, false, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        workbench.update(cx, |wb, cx| {
            wb.place(
                tab.group.unwrap(),
                Some(tab.tab),
                std::rc::Rc::new(item),
                cx,
            )
        });
    });
    cx.run_until_parked();
    draw(cx);
    let rows = sidebar.read_with(cx, |s, _| s.rows_for_test());
    assert_eq!(rows.len(), 1, "the terminal is listed: {rows:?}");

    let card = sidebar.read_with(cx, |s, _| s.shown_for_test().unwrap());
    let original = sidebar.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(original.len(), 1);
    cx.update(|_, cx| crate::features::ui_templates::install_afterglow(cx));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.workbench_template = Some("afterglow".into()),
                cx,
            )
        })
    });
    cx.run_until_parked();
    draw(cx);
    let button = cx.debug_bounds("template-add-terminal").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let next = sidebar.read_with(cx, |s, _| s.tabs_for_test(&card));
    workbench.update(cx, |w, cx| w.shutdown(cx));
    assert_eq!(next.len(), 2);
    assert!(next.contains(&original[0]));
}

#[gpui::test]
fn template_root_uses_live_sessions_and_reuses_the_workbench(cx: &mut TestAppContext) {
    use po_ui_templates::ui::prelude::*;
    let (shell, cx) = setup_agent_view(cx);
    assert!(cx.debug_bounds("agent-sidebar").is_some());
    let (sessions, bench) =
        shell.read_with(cx, |s, _| (s.agent.sessions.clone(), s.agent.bench.clone()));
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Launch notes", None);
        cx.notify();
        id
    });
    shell.update(cx, |s, cx| {
        s.agent.live.override_for_test(Some(|cx| {
            row()
                .size_full()
                .child(
                    column().w(px(260.)).children(
                        cx.sessions()
                            .filter(|s| s.title() == "Launch notes")
                            .map(|s| {
                                text(s.title())
                                    .h(px(44.))
                                    .on_click(cx.actions().open_chat(s.id()))
                            }),
                    ),
                )
                .child(cx.workbench().flex_1())
        }));
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar").is_none());
    let button = cx
        .debug_bounds("template-open-chat")
        .expect("real card from Sessions");
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card.clone())
    );
    shell.update(cx, |s, cx| {
        s.agent.live.override_for_test(None);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar").is_some());
    assert_eq!(
        shell.read_with(cx, |s, _| s.agent.bench.entity_id()),
        bench.entity_id()
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(card)
    );
}

#[gpui::test]
fn design_style_prefills_a_local_launcher_and_never_overwrites_an_unsent_draft(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    draw(cx);
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    view.update_in(cx, |s, w, cx| {
        let started = s.agent.sessions.update(cx, |sessions, cx| {
            sessions.design_style(root.path().to_owned(), "customize this".into(), w, cx)
        });
        assert!(started);
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        let input = s.agent.launcher.read(cx).tab_input(tab).unwrap();
        assert_eq!(input.read(cx).text(), "customize this");
        assert!(!s.agent.sessions.update(cx, |sessions, cx| {
            sessions.design_style(other.path().to_owned(), "do not overwrite".into(), w, cx)
        }));
        assert_eq!(s.agent.bench.read(cx).tab_root(tab).unwrap(), root.path());
        assert_eq!(input.read(cx).text(), "customize this");
    });
}

#[gpui::test]
fn native_template_recovery_does_not_require_a_template_button(cx: &mut TestAppContext) {
    let (shell, cx) = setup_agent_view(cx);
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    shell.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.workbench_template = Some("broken-view".into());
                    p.experimental.left_sidebar_template =
                        Some(("broken-view".into(), "grid".into()));
                },
                cx,
            )
        });
    });
    command(&shell, cx, Command::RestoreOfficialTemplate);
    cx.run_until_parked();
    draw(cx);
    shell.read_with(cx, |s, cx| {
        let exp = &s.prefs.store.read(cx).state.experimental;
        assert_eq!(exp.workbench_template.as_deref(), Some("official"));
        assert!(exp.left_sidebar_template.is_none());
        assert_eq!(sessions.entity_id(), s.agent.sessions.entity_id());
    });
}

#[gpui::test]
fn template_keeps_selected_card_beyond_cap_and_accepts_keyboard_events(cx: &mut TestAppContext) {
    use po_ui_templates::ui::prelude::*;
    let (shell, cx) = setup_agent_view(cx);
    let sessions = shell.read_with(cx, |s, _| s.agent.sessions.clone());
    let first = sessions.update(cx, |s, cx| {
        let first = s.add_saved_session_for_test("Pinned selection", None);
        for i in 0..168 {
            s.add_saved_session_for_test(&format!("Other {i}"), None);
        }
        cx.notify();
        first
    });
    cx.update(|window, cx| {
        sessions.update(cx, |s, cx| s.show_card(&first, None, window, cx));
    });
    shell.update(cx, |s, cx| {
        s.agent.live.override_for_test(Some(|cx| {
            let active = cx
                .sessions()
                .find(|card| Some(card.id()) == cx.active_chat_id());
            if cx.sessions().count() != 160
                || active.map(|card| card.title()) != Some("Pinned selection")
            {
                return text("Missing active card");
            }
            let button = text("Toggle").w(px(180.)).h(px(70.));
            if cx.toggled(3) {
                button.on_click(cx.actions().open_chat(cx.active_chat_id().unwrap()))
            } else {
                button.on_click(cx.actions().toggle(3))
            }
        }));
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let button = cx
        .debug_bounds("template-toggle")
        .expect("active card in capped projection");
    cx.update(|w, cx| w.focus_next(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("template-open-chat").is_some(),
        "Enter activates a focused card at {button:?}"
    );
    assert_eq!(
        sessions.read_with(cx, |s, _| s.shown_for_test()),
        Some(first)
    );
}

#[gpui::test]
fn template_scrolling_rows_and_workbench_keep_their_bounds_when_files_opens(
    cx: &mut TestAppContext,
) {
    use po_ui_templates::ui::prelude::*;
    let (shell, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    shell.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| p.set_right_open(false, cx));
        s.agent.live.override_for_test(Some(|ui| {
            row()
                .size_full()
                .child(column().scroll_y().w(px(180.)).children((0..160).map(|i| {
                    text(format!("Session {i}"))
                        .h(px(30.))
                        .on_click(ui.actions().toggle(1))
                })))
                .child(ui.workbench().flex_1())
        }));
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx);
    let before = cx.debug_bounds("template-toggle").expect("scroll row");
    assert!(
        before.size.height >= gpui::px(29.),
        "scroll rows collapsed to {before:?}"
    );
    // The stored drawer preference may already be open. Exercise both states explicitly.
    shell.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| p.set_right_open(true, cx))
    });
    cx.run_until_parked();
    draw(cx);
    let drawer = cx
        .debug_bounds("inspector-drawer-header")
        .expect("visible drawer");
    let work = cx
        .debug_bounds("agent-view-template-root")
        .expect("custom view");
    assert!(
        work.right() <= drawer.left() + gpui::px(1.),
        "drawer {drawer:?} overlaps {work:?}"
    );
    assert!(work.size.width > gpui::px(200.));
}

#[gpui::test]
fn community_panel_webview_requires_consent_and_follows_split_visibility(cx: &mut TestAppContext) {
    use crate::features::{
        agent_bench::{AgentBenchEvent, Edge},
        ui_templates::install_for_test,
    };
    use gpui_kit::Styled;
    use po_ui_templates::{bundle::Bundle, surface::*};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("desk");
    std::fs::create_dir_all(&path).unwrap();
    let publish = |address: &str| {
        let mut bundle = Bundle {
            id: "desk".into(),
            schema_version: 2,
            ..Default::default()
        };
        bundle.panels.insert(
            "reader".into(),
            panel()
                .size_full()
                .child(text("Reader"))
                .child(webview(address).flex_1())
                .export(Region::Panel)
                .unwrap(),
        );
        std::fs::write(
            path.join("manifest.json"),
            serde_json::to_vec(&bundle).unwrap(),
        )
        .unwrap();
    };
    publish("https://example.com/");
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        install_for_test(cx, dir.path());
    });
    let (bench, launcher, sessions) = view.read_with(cx, |s, _| {
        (
            s.agent.bench.clone(),
            s.agent.launcher.clone(),
            s.agent.sessions.clone(),
        )
    });
    let card = sessions.update_in(cx, |s, window, cx| {
        let card = s.add_saved_session_for_test("Left chat", None);
        s.show_for_test(&card, window, cx);
        card
    });
    cx.run_until_parked();
    draw(cx);
    let chat = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    bench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::Split {
            tab: chat,
            edge: Edge::Right,
        })
    });
    cx.run_until_parked();
    draw(cx);
    let (group, tab) = bench.read_with(cx, |b, _| b.active_blank_launcher().unwrap());
    let servers =
        |cx: &mut VisualTestContext| cx.update(|w, _| crate::web_host::live_host_count(w));
    let before = servers(cx);
    wear_panel_style(&view, cx, Some("desk"));
    launcher.update_in(cx, |s, w, cx| {
        s.open_panel(group, tab, "desk", "reader", w, cx)
    });
    let settle = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        draw(cx);
        cx.run_until_parked();
    };
    let click = |cx: &mut VisualTestContext, key: &'static str| {
        let point = cx.debug_bounds(key).expect(key).center();
        cx.simulate_click(point, Modifiers::none());
        settle(cx);
    };
    settle(cx);
    assert_eq!(servers(cx), before);
    assert!(cx.debug_bounds("panel-web-frame").is_none());
    click(cx, "panel-web-load");
    let rect = cx
        .debug_bounds("panel-web-frame")
        .expect("webview after a click");
    assert!(rect.size.height > px(200.) && rect.size.width > px(120.));
    assert_eq!(servers(cx), before + 1);
    // A closed Files preview used to mask every native web view in Agent.
    settle(cx);
    assert_eq!(cx.update(|w, _| crate::web_host::visible_host_count(w)), 1);

    // Focus and a refresh of the same package must preserve the visible sibling.
    let left = bench.read_with(cx, |b, _| b.group_of(chat).unwrap());
    click(
        cx,
        Box::leak(format!("workbench-pane-name-{left}").into_boxed_str()),
    );
    assert_eq!(bench.read_with(cx, |b, _| b.active_tab()), Some(chat));
    cx.update(|_, cx| install_for_test(cx, dir.path()));
    settle(cx);
    assert_eq!(servers(cx), before + 1);
    assert_eq!(cx.update(|w, _| crate::web_host::visible_host_count(w)), 1);
    click(cx, "panel-web-reload");
    assert_eq!(servers(cx), before + 1);
    click(cx, "panel-web-stop");
    assert_eq!(servers(cx), before);

    // Even a same-origin address change is a new request from the package.
    click(cx, "panel-web-load");
    publish("https://example.com/changed");
    cx.update(|_, cx| install_for_test(cx, dir.path()));
    settle(cx);
    assert_eq!(servers(cx), before);
    click(cx, "panel-web-load");
    assert_eq!(servers(cx), before + 1);
    bench.update(cx, |b, cx| b.set_content_visible(false, cx));
    settle(cx);
    assert_eq!(servers(cx), before);
    bench.update(cx, |b, cx| b.set_content_visible(true, cx));
    settle(cx);
    assert_eq!(servers(cx), before);
    click(cx, "panel-web-load");
    assert_eq!(servers(cx), before + 1);
    bench.update(cx, |b, cx| b.close_tab(tab, cx));
    settle(cx);
    assert_eq!(servers(cx), before);
}

#[gpui::test]
fn native_region_views_compose_real_controls_and_unmount_with_the_style(cx: &mut TestAppContext) {
    use crate::features::{settings::LeftSidebarLayout, ui_templates::install_regions_for_test};
    use po_ui_templates::native::Regions;
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1280.), px(840.)));
    let regions = Regions {
        sidebar: Some(|ui| {
            div()
                .flex()
                .flex_col()
                .size_full()
                .debug_selector(|| "native-sidebar".into())
                .children(ui.computers.take())
                .children(ui.heading.take())
                .children(ui.list.take())
                .children(ui.account.take())
                .into_any_element()
        }),
        computer_tile: Some(|ui| {
            let mark = ui.mark.take().unwrap();
            assert!(ui.mark.is_none());
            div()
                .debug_selector(|| "native-tile".into())
                .child(mark)
                .into_any_element()
        }),
        machine_header: Some(|ui| {
            div()
                .flex()
                .debug_selector(|| "native-machine".into())
                .children(ui.new_chat.take())
                .children(ui.identity.take())
                .children(ui.more.take())
                .into_any_element()
        }),
        launcher: Some(|ui| {
            div()
                .w_full()
                .debug_selector(|| "native-launcher".into())
                .children(ui.location.take())
                .children(ui.composer.take())
                .into_any_element()
        }),
        composer: Some(|ui| {
            // Deliberately leave the editor and primary action to the host.
            div()
                .debug_selector(|| "native-toolbar".into())
                .children(ui.picker.take())
                .into_any_element()
        }),
        ..Default::default()
    };
    cx.update(|_, cx| install_regions_for_test(cx, "regions", regions));
    let switch = |cx: &mut VisualTestContext, on: bool| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                        p.experimental.workbench_template = on.then(|| "regions".to_string());
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
    };
    let hooks = [
        "native-sidebar",
        "native-machine",
        "native-tile",
        "native-launcher",
        "native-toolbar",
    ];
    for on in [true, false] {
        switch(cx, on);
        for selector in hooks {
            assert_eq!(cx.debug_bounds(selector).is_some(), on, "{selector}");
        }
        for selector in [
            "launcher-send",
            "launcher-composer-input",
            "launcher-agent-picker",
            "agent-sidebar-rail-header-title",
        ] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        if on {
            let picker = cx.debug_bounds("launcher-agent-picker").unwrap();
            cx.simulate_click(picker.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            assert!(cx.debug_bounds("launcher-agent-popover").is_some());
            cx.simulate_keystrokes("escape");
        }
    }
}

#[gpui::test]
fn native_pane_header_preserves_drag_context_split_and_close(cx: &mut TestAppContext) {
    use crate::features::ui_templates::install_regions_for_test;
    use po_ui_templates::native::Regions;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1320.), px(840.)));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let bench = view.read_with(cx, |s, _| s.agent.bench.clone());
    let card = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Region view", None);
        cx.notify();
        id
    });
    sessions.update_in(cx, |s, w, cx| s.show_for_test(&card, w, cx));
    let regions = Regions {
        chat_card: Some(|ui| {
            div()
                .debug_selector(|| "native-chat-card".into())
                .h(px(ui.height))
                .flex()
                .w_full()
                .children(ui.title.take())
                .children(ui.mark.take())
                .into_any_element()
        }),
        pane_header: Some(|ui| {
            let title = ui.title_view.take().unwrap().text_color(ui.inks.muted);
            let name = ui.caption(title);
            let mark = ui.mark_with(ui.inks.primary);
            assert!(ui.mark().is_none());
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .debug_selector(|| "native-caption".into())
                .children(name)
                .children(ui.location.take())
                .children(mark)
                .into_any_element()
        }),
        ..Default::default()
    };
    cx.update(|_, cx| install_regions_for_test(cx, "header", regions));
    let switch = |cx: &mut VisualTestContext, on: bool| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.workbench_template = on.then(|| "header".to_string());
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
    };
    switch(cx, true);
    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&card))[0];
    let keys_for = |cx: &mut VisualTestContext, tab| {
        let group = bench
            .read_with(cx, |b, cx| b.global_tabs(cx))
            .into_iter()
            .find(|t| t.tab == tab)
            .and_then(|t| t.group)
            .expect("the original tab must still be visible after reflow");
        move |name: &str| -> &'static str {
            Box::leak(format!("workbench-pane-{name}-{group}").into_boxed_str())
        }
    };
    let key = keys_for(cx, tab);
    assert!(cx.debug_bounds("native-chat-card").is_some());
    assert!(cx.debug_bounds(key("location")).is_some());
    let bar = cx.debug_bounds(key("bar")).unwrap();
    let grip = cx.debug_bounds(key("grip")).unwrap();
    assert_eq!(bar.size.height, px(48.));
    assert_eq!(grip.size.width, px(22.));
    assert!(cx.debug_bounds(key("name")).unwrap().left() < grip.left());
    let split = cx.debug_bounds(key("split-right")).unwrap();
    assert!(split.left() >= grip.right());
    cx.simulate_click(split.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let tabs = sessions.read_with(cx, |s, _| s.tabs_for_test(&card));
    assert_eq!(tabs.len(), 2);
    let beside = *tabs.iter().find(|id| **id != tab).unwrap();
    // Reflow assigns fresh group IDs, not new session identities.
    let key = keys_for(cx, tab);
    assert!(cx.debug_bounds(key("bar")).unwrap().size.width < bar.size.width);
    assert!(cx.debug_bounds(key("close")).is_some());
    let other = keys_for(cx, beside);
    let close = cx.debug_bounds(other("close")).unwrap();
    cx.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        sessions.read_with(cx, |s, _| s.tabs_for_test(&card)),
        vec![tab]
    );
    switch(cx, false);
    let key = keys_for(cx, tab);
    assert!(cx.debug_bounds("native-caption").is_none());
    assert!(cx.debug_bounds("native-chat-card").is_none());
    assert!(cx.debug_bounds(key("location")).is_none());
    let chat_bar = cx.debug_bounds(key("bar")).unwrap();
    assert_eq!(chat_bar.size.height, px(48.));
    assert!(cx.debug_bounds(key("menu")).is_none());
    let name = cx.debug_bounds(key("name")).unwrap();
    let title = point(name.left() + px(16.), name.center().y);
    // The empty middle of the header reveals Copy along with split and close.
    cx.simulate_mouse_move(chat_bar.center(), None, Modifiers::none());
    draw(cx);
    let copy = cx.debug_bounds(key("copy-chat-id")).expect("hovering the header offers the chat ID");
    assert_eq!(copy.center().y, chat_bar.center().y);
    cx.simulate_click(copy.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("thread-Region view".to_owned())
    );
    assert!(cx.debug_bounds("workbench-menu-close-tab").is_none());
    cx.simulate_mouse_down(title, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(title, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("workbench-menu-close-tab").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds(key("grip")).unwrap().left() < cx.debug_bounds(key("name")).unwrap().left()
    );
    if cx.debug_bounds("inspector-drawer-header").is_none() {
        command(&view, cx, Command::ToggleRightSidebar);
        draw(cx);
    }
    let drawer_header = cx.debug_bounds("inspector-drawer-header").unwrap();
    assert_eq!(drawer_header.size.height, px(48.));
    // Headerless Windows and Linux CSD reserve the first row for caption buttons.
    let chat_bar = cx.debug_bounds(key("bar")).unwrap();
    let captions = cx
        .update(|window, _| crate::app::chrome::window_frame::window_controls::should_show(window));
    let caption_height = if captions {
        let close = cx.debug_bounds("window-control-close").unwrap();
        assert_eq!(close.top(), chat_bar.top());
        assert_eq!(close.size.height, px(40.));
        close.size.height
    } else {
        px(0.)
    };
    assert_eq!(
        drawer_header.center().y,
        chat_bar.center().y + caption_height
    );
    let divider = cx.debug_bounds("inspector-drawer-header-divider").unwrap();
    assert_eq!(divider.left() - drawer_header.left(), px(14.));
    assert_eq!(drawer_header.right() - divider.right(), px(14.));

    // Styles can declare DrawerDivider::None or custom inset via components.rs.
    let mut no_divider =
        po_ui_templates::native::GroupedStyle::with_component_type("drawer-none", |_| Ok(()));
    no_divider.components = Some(|v, dark| {
        let mut c = po_ui_templates::visuals::ComponentStyles::for_mode(v, dark);
        c.drawer.divider = po_ui_templates::visuals::DrawerDivider::None;
        c
    });
    let mut wide_divider =
        po_ui_templates::native::GroupedStyle::with_component_type("drawer-inset", |_| Ok(()));
    wide_divider.components = Some(|v, dark| {
        let mut c = po_ui_templates::visuals::ComponentStyles::for_mode(v, dark);
        c.drawer.divider = po_ui_templates::visuals::DrawerDivider::Inset(22.);
        c
    });
    cx.update(|_, cx| {
        crate::features::ui_templates::install_native_for_test(cx, &no_divider);
        crate::features::ui_templates::install_native_for_test(cx, &wide_divider);
    });
    for (id, expected_inset) in [("drawer-none", None), ("drawer-inset", Some(px(22.)))] {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.experimental.workbench_template = Some(id.to_string()),
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
        let header = cx.debug_bounds("inspector-drawer-header").unwrap();
        match expected_inset {
            None => assert!(cx.debug_bounds("inspector-drawer-header-divider").is_none()),
            Some(inset) => {
                let d = cx.debug_bounds("inspector-drawer-header-divider").unwrap();
                assert_eq!(d.left() - header.left(), inset);
                assert_eq!(header.right() - d.right(), inset);
            }
        }
    }
}

#[gpui::test]
fn user_width_survives_a_style_switch_even_at_the_old_default(cx: &mut TestAppContext) {
    use crate::features::settings::LeftSidebarLayout;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let mut custom =
        po_ui_templates::native::GroupedStyle::with_component_type("wider", |_| Ok(()));
    custom.components = Some(|v, dark| {
        let mut c = po_ui_templates::visuals::ComponentStyles::for_mode(v, dark);
        c.sidebar.width = Some(378.);
        c
    });
    cx.update(|_, cx| crate::features::ui_templates::install_native_for_test(cx, &custom));
    let prefs = view.read_with(cx, |s, _| s.prefs.store.clone());
    let set_layout = |cx: &mut VisualTestContext, layout| {
        prefs.update(cx, |p, cx| {
            p.change(|p| p.experimental.left_sidebar_layout = layout, cx)
        });
        cx.run_until_parked();
        draw(cx);
    };
    let switch = |cx: &mut VisualTestContext, other: bool| {
        prefs.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.workbench_template = other.then(|| "wider".to_string());
                },
                cx,
            )
        });
        cx.run_until_parked();
        draw(cx);
    };
    let width =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.panes.read(cx).explorer().width);
    set_layout(cx, LeftSidebarLayout::ComputerGrid);
    assert_eq!(width(cx), 250.);
    command(&view, cx, Command::ToggleExplorer);
    command(&view, cx, Command::ToggleExplorer);
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            p.resize_collapsed_by_keyboard(panes::ResizeIntent::Decrease, false, cx);
        })
    });
    assert_eq!(prefs.read_with(cx, |p, _| p.state.explorer_width), None);
    switch(cx, true);
    assert_eq!(width(cx), 378.);
    switch(cx, false);
    assert_eq!(width(cx), 250.);
    drag(&view, cx, (252., 400.), &[(322., 400.)], true);
    assert_eq!(width(cx), 320.);
    assert_eq!(
        prefs.read_with(cx, |p, _| p.state.explorer_width),
        Some(320.)
    );
    switch(cx, true);
    assert_eq!(width(cx), 320.);
    switch(cx, false);
    set_layout(cx, LeftSidebarLayout::ComputerRail);
    set_layout(cx, LeftSidebarLayout::ComputerGrid);
    assert_eq!(
        width(cx),
        320.,
        "manual 320 must not revert to the grid default"
    );
    drag(&view, cx, (322., 400.), &[(292., 400.)], true);
    switch(cx, true);
    assert_eq!(width(cx), 290., "manual 290 must not follow the next style");
}

#[gpui::test]
fn path_and_saved_headings_remeasure_together_when_only_spacing_changes(cx: &mut TestAppContext) {
    use crate::features::{settings::LeftSidebarLayout, ui_templates::install_native_for_test};
    use po_ui_templates::{native::GroupedStyle, visuals::ComponentStyles};
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1260.), px(860.)));
    let mut style = GroupedStyle::with_component_type("spaced", |_| Ok(()));
    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        c.path_heading.margin_top = 8.;
        c
    });
    cx.update(|_, cx| install_native_for_test(cx, &style));
    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let (path, saved, space) = sessions.update(cx, |s, cx| {
        s.add_saved_session_for_test("Home", None);
        let root = crate::platform::paths::home_dir().join("code").join("site");
        let path = s.add_saved_session_for_test("Project", Some(root));
        let saved = s.add_saved_session_for_test("Saved", None);
        let space = s.add_space_for_test("Work");
        s.move_for_test(&saved, Some(space.clone()), cx);
        cx.notify();
        (path, saved, space)
    });
    let selector = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let path_key = selector(format!("agent-sidebar-path-local-{path}"));
    let group_key = selector(format!("agent-sidebar-heading-{space}"));
    let project_key = selector(format!("agent-sidebar-card-mark-{path}"));
    let saved_key = selector(format!("agent-sidebar-card-mark-{saved}"));
    let measure = |cx: &mut VisualTestContext, name: Option<&str>| {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.left_sidebar_layout = LeftSidebarLayout::ComputerGrid;
                        p.experimental.workbench_template = name.map(str::to_owned);
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
        let folder = cx.debug_bounds(path_key).unwrap();
        let group = cx.debug_bounds(group_key).unwrap();
        let project = cx.debug_bounds(project_key).unwrap();
        let saved = cx.debug_bounds(saved_key).unwrap();
        assert!(folder.bottom() <= project.top() && group.bottom() <= saved.top());
        (
            group.top() - folder.top(),
            project.top() - folder.bottom(),
            saved.top() - group.bottom(),
        )
    };
    let normal = measure(cx, None);
    let spaced = measure(cx, Some("spaced"));
    assert_eq!(spaced.0, normal.0 + px(8.));
    assert_eq!((spaced.1, spaced.2), (normal.1, normal.2));
    assert_eq!(measure(cx, None), normal);
}

#[gpui::test]
fn ade_blank_computer_mention_on_the_first_keystroke(cx: &mut TestAppContext) {
    check_new_chat_computer(cx, Some("poster"));
}

#[gpui::test]
fn ade_blank_computer_mention_keeps_location_and_editor_fixed(cx: &mut TestAppContext) {
    check_new_chat_computer(cx, None);
}

fn check_new_chat_computer(cx: &mut TestAppContext, template: Option<&'static str>) {
    use crate::features::{cloud::account, flags, computers};
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1000.), px(710.)));
    if let Some(template) = template {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.experimental.workbench_template = Some(template.into()),
                    cx,
                )
            });
        });
    }
    cx.update(|w, cx| {
        w.activate_window();
        let (broker, browser) = po_client::cloud_access::account::account_fixture();
        account::install_fixture(broker, browser, cx);
        flags::open_personal_computers_rollout(cx);
        let data = serde_json::json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"CNM","state":"active","online":true,
            "folders":[{"name":"Project","id":"11111111-1111-4111-8111-111111111111","revision":2,
                "state":"active","capabilities":["folder.read","folder.write","folder.shell"]}]}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx, |h, cx| {
            h.install_fixture(&data, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", cx);
            h.install(pool, h.devices().to_vec(), cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
    let input = view.read_with(cx, |s, cx| {
        let (_, tab) = s
            .agent
            .bench
            .read(cx)
            .active_blank_launcher()
            .expect("This Mac");
        s.agent.launcher.read(cx).tab_input(tab).unwrap()
    });
    let original_location = cx.debug_bounds("launcher-place");
    let original_card = cx.debug_bounds("launcher-composer-card");
    assert!(cx.debug_bounds("chat-computers").is_none());
    let editor = cx
        .debug_bounds("launcher-composer-input")
        .expect("empty editor");
    cx.simulate_click(editor.center(), Modifiers::none());
    draw(cx);
    cx.simulate_input("@");
    draw(cx);
    assert_eq!(input.read_with(cx, |i, cx| i.current_text(cx)), "@");
    assert!(
        cx.debug_bounds("computer-picker").is_some(),
        "the first @ opens the picker"
    );
    assert!(
        cx.debug_bounds("computer-peer-0").is_some(),
        "CNM is available"
    );
    // A direct submit can arrive without passing through key capture.
    input.update(cx, |_, cx| {
        cx.emit(crate::ui::form_input::InputEvent::Submit)
    });
    draw(cx);
    assert_eq!(input.read_with(cx, |i, cx| i.current_text(cx)), "@");
    assert!(cx.debug_bounds("computer-peer-0").is_some());
    cx.simulate_keystrokes("enter");
    draw(cx);
    let tag = cx.debug_bounds("chat-computer").expect("selected CNM");
    if template.is_none() {
        assert_eq!(cx.debug_bounds("launcher-place"), original_location);
        assert_eq!(cx.debug_bounds("launcher-composer-card"), original_card);
        assert_eq!(cx.debug_bounds("launcher-composer-input"), Some(editor));
        let leading = cx
            .debug_bounds("launcher-permission")
            .or_else(|| cx.debug_bounds("launcher-attach-trigger"))
            .unwrap();
        assert!(tag.left() >= leading.right());
        assert!((tag.center().y - leading.center().y).abs() <= px(1.));
        assert!(tag.right() <= cx.debug_bounds("launcher-send").unwrap().left());
    }
    cx.simulate_input("你好");
    assert_eq!(
        input.read_with(cx, |i, cx| i.current_text(cx)).trim(),
        "你好"
    );

    let sessions = view.read_with(cx, |s, _| s.agent.sessions.clone());
    let card = sessions.read_with(cx, |s, _| s.shown_for_test()).unwrap();
    cx.update(|w, cx| sessions.update(cx, |s, cx| s.new_session(Some("second".into()), w, cx)));
    cx.run_until_parked();
    draw(cx);
    let (bench, tab, next) = view.read_with(cx, |s, cx| {
        let (_, tab) = s.agent.bench.read(cx).active_blank_launcher().unwrap();
        (
            s.agent.bench.clone(),
            tab,
            s.agent.launcher.read(cx).tab_input(tab).unwrap(),
        )
    });
    assert_ne!(next.entity_id(), input.entity_id());
    assert!(cx.debug_bounds("chat-computer").is_none());
    assert!(next.read_with(cx, |i, cx| i.current_text(cx)).is_empty());
    // Preparing a chat temporarily prevents creation, but editing stays live.
    use crate::features::agent_bench::ItemKind;
    let permit = bench
        .update(cx, |b, cx| b.reserve_creation(ItemKind::Chat, tab, cx))
        .unwrap();
    draw(cx);
    let editor = cx.debug_bounds("launcher-composer-input").unwrap();
    cx.simulate_click(editor.center(), Modifiers::none());
    draw(cx);
    cx.simulate_input("@");
    draw(cx);
    assert!(
        cx.debug_bounds("computer-peer-0").is_some(),
        "the picker does not depend on admission to start a session"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("computer-picker").is_none());
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("@");
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert!(
        cx.debug_bounds("chat-computer").is_some(),
        "a quick Enter in New Chat selects the computer"
    );
    bench.update(cx, |b, cx| b.cancel_creation(permit, cx));
    cx.update(|w, cx| sessions.update(cx, |s, cx| s.show_card(&card, None, w, cx)));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("chat-computer").is_some());
}
