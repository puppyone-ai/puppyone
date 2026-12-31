//! Exercise the independent Appearance switches for sidebar layout and session icons.
use super::*;
use crate::features::settings::{ComputersPanel, DeviceWall, LeftSidebarLayout, Page, Preferences};

pub(super) fn click(cx: &mut VisualTestContext, selector: &str) {
    let b = cx
        .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

fn setup_grid(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    // The shared integration harness explicitly pins Tree for legacy tests.
    let (view, cx) = setup_agent_view(cx);
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::default(),
                cx,
            )
        });
    });
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

pub(super) fn enable(view: &Entity<Shell>, cx: &mut VisualTestContext, enabled: bool) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.ade_onboarding_completed = true;
                    p.experimental.sidebar_computers = enabled;
                },
                cx,
            )
        });
    });
    cx.run_until_parked();
    draw(cx);
}

fn toggle_experiment(view: &Entity<Shell>, cx: &mut VisualTestContext, selector: &'static str) {
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    if cx.debug_bounds(selector).is_none() {
        super::super::appearance_settings::click_appearance(cx, "advanced-style-tools");
    }
    let switch = sidebar_setting(cx, selector);
    cx.simulate_click(switch.center(), Modifiers::none());
    cx.run_until_parked();
    command(view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
}

fn hide_icons(view: &Entity<Shell>, cx: &mut VisualTestContext, hidden: bool) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.hide_sidebar_session_icons = hidden, cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn appearance_switch_round_trips_without_overwriting_the_current_layout(cx: &mut TestAppContext) {
    // Start a new Agent window with the shipping preferences, without the tree fixture.
    let (view, cx) = setup_with_shell(cx, Shell::new);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(960.)));
    cx.run_until_parked();
    draw(cx);
    let selector = "experimental-switch-sidebarComputers";
    let initial = view.read_with(cx, |s, cx| {
        let prefs = &s.prefs.store.read(cx).state;
        assert!(prefs.experimental.sidebar_computers);
        assert_eq!(prefs.experimental.computers_panel, ComputersPanel::TwoLevels);
        assert_eq!(prefs.experimental.device_wall, DeviceWall::Pictures);
        assert!(prefs.experimental.hide_sidebar_session_icons);
        assert!(prefs.experimental.iphone_mirroring);
        let mut legacy = serde_json::to_value(prefs).unwrap();
        legacy["experimental"]
            .as_object_mut()
            .unwrap()
            .remove("sidebar_computers");
        let legacy: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(legacy.experimental.sidebar_computers);
        s.agent.sessions.read(cx).shown_for_test()
    });
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_none());
    click(cx, "toggle-right-sidebar");
    assert!(cx.debug_bounds("computers-panel-wall").is_some());
    click(cx, "inspector-computer-identity");
    assert!(cx.debug_bounds("computers-panel-wall").is_none());
    for enabled in [false, true] {
        toggle_experiment(&view, cx, selector);
        view.read_with(cx, |s, cx| {
            let prefs = &s.prefs.store.read(cx).state;
            assert_eq!(prefs.experimental.sidebar_computers, enabled);
            assert!(prefs.experimental.hide_sidebar_session_icons);
            assert_eq!(
                prefs.experimental.left_sidebar_layout,
                LeftSidebarLayout::ComputerGrid
            );
            let stored: Preferences =
                serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
            assert_eq!(stored.experimental.sidebar_computers, enabled);
            assert_eq!(s.agent.sessions.read(cx).shown_for_test(), initial);
        });
        assert_eq!(
            cx.debug_bounds("agent-sidebar-device-local").is_some(),
            enabled
        );
        // The computers open beside the chat, from the button at the top right.
        assert!(cx.debug_bounds("agent-sidebar-overview").is_none());
        assert_eq!(
            cx.debug_bounds("toggle-right-sidebar-mark").is_none(),
            enabled
        );
        assert_eq!(
            cx.debug_bounds("agent-sidebar-computer-grid").is_some(),
            !enabled
        );
        assert_eq!(
            cx.debug_bounds("agent-sidebar-grid-machine-local")
                .is_some(),
            !enabled
        );
        assert!(cx.debug_bounds("device-home").is_none());
    }
}

#[gpui::test]
fn sidebar_icon_switch_is_independent_of_the_computer_sidebar(cx: &mut TestAppContext) {
    let selector = "experimental-switch-hideSidebarSessionIcons";
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let id = sessions.add_saved_session_for_test("Review", None);
            cx.notify();
            id
        })
    });
    let mark: &str = Box::leak(format!("agent-sidebar-card-mark-{card}").into_boxed_str());
    let title: &str = Box::leak(format!("agent-sidebar-card-title-{card}").into_boxed_str());
    cx.simulate_resize(size(px(1440.), px(960.)));
    cx.run_until_parked();
    draw(cx);
    let grid_left = cx.debug_bounds(title).unwrap().left();
    assert!(cx.debug_bounds(mark).is_some());
    toggle_experiment(&view, cx, selector);
    assert!(cx.debug_bounds(mark).is_none());
    assert_eq!(cx.debug_bounds(title).unwrap().left(), grid_left);
    for enabled in [true, false] {
        enable(&view, cx, enabled);
        let label = cx.debug_bounds(title).expect("chat remains visible");
        assert!(cx.debug_bounds(mark).is_none());
        if enabled {
            let name = cx.debug_bounds("agent-sidebar-device-title-local").unwrap();
            assert!((name.left() - label.left()).abs() <= px(1.));
        } else {
            assert_eq!(label.left(), grid_left);
        }
        cx.simulate_mouse_move(label.center(), None, Modifiers::none());
        draw(cx);
        assert!(cx.debug_bounds(mark).is_none());
        assert_eq!(cx.debug_bounds(title).unwrap().left(), label.left());

        command(&view, cx, Command::SearchSessions);
        draw(cx);
        cx.simulate_input("Review");
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("agent-sidebar-search").is_some());
        assert_eq!(cx.debug_bounds(title).unwrap().left(), label.left());
        assert!(cx.debug_bounds(mark).is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
    }
    enable(&view, cx, true);
    toggle_experiment(&view, cx, selector);
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(cx.debug_bounds(mark).is_some());
    enable(&view, cx, false);
    assert!(cx.debug_bounds(mark).is_some());
}

#[gpui::test]
fn sidebar_icon_visibility_follows_the_choice_across_all_default_layouts(cx: &mut TestAppContext) {
    use LeftSidebarLayout::*;
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let id = sessions.add_saved_session_for_test("Review", None);
            cx.notify();
            id
        })
    });
    let selector = |part: &str| -> &'static str {
        Box::leak(format!("agent-sidebar-{part}-{card}").into_boxed_str())
    };
    let mark = selector("card-mark");
    let title = selector("card-title");
    let meta = selector("two-line-provider-logo");
    let row = selector("two-line-row");
    for (layout, two_line) in [
        (ComputerGrid, false),
        (Arc, false),
        (ComputerRail, false),
        (MachineSections, false),
        (Tree, false),
        (TwoLine, true),
        (ComputerGrid, true),
        (Arc, true),
        (ComputerRail, true),
    ] {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.left_sidebar_layout = layout;
                        p.experimental.left_sidebar_grid_two_line = two_line;
                        p.experimental.left_sidebar_rail_two_line = two_line;
                    },
                    cx,
                );
            });
        });
        cx.run_until_parked();
        draw(cx);
        let bounds = if two_line { row } else { title };
        let left = cx.debug_bounds(bounds).expect("visible session").left();
        let icon = if two_line { meta } else { mark };
        assert!(cx.debug_bounds(icon).is_some(), "{layout:?}");
        hide_icons(&view, cx, true);
        assert!(cx.debug_bounds(mark).is_none(), "{layout:?}");
        assert!(cx.debug_bounds(meta).is_none(), "{layout:?}");
        assert_eq!(cx.debug_bounds(bounds).unwrap().left(), left, "{layout:?}");
        hide_icons(&view, cx, false);
        assert!(cx.debug_bounds(icon).is_some(), "{layout:?}");
    }
}

#[gpui::test]
fn computer_sidebar_aligns_terminal_and_chat_titles_without_icons(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;

    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (sessions, bench) =
        view.read_with(cx, |s, _| (s.agent.sessions.clone(), s.agent.bench.clone()));
    let tab = bench.read_with(cx, |b, cx| b.global_tabs(cx)[0].clone());
    view.update_in(cx, |_, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, false, w, cx));
        let item = TerminalItem::of(terminal, "repo".into(), None);
        bench.update(cx, |b, cx| {
            b.place(
                tab.group.unwrap(),
                Some(tab.tab),
                std::rc::Rc::new(item),
                cx,
            )
        });
    });
    cx.run_until_parked();
    let terminal = sessions.read_with(cx, |s, _| s.shown_for_test().unwrap());
    let chat = sessions.update(cx, |s, cx| {
        let id = s.add_saved_session_for_test("Review", None);
        cx.notify();
        id
    });
    let icon: &str = Box::leak(format!("agent-sidebar-card-mark-{terminal}").into_boxed_str());
    let title: &str = Box::leak(format!("agent-sidebar-card-title-{terminal}").into_boxed_str());
    let other: &str = Box::leak(format!("agent-sidebar-card-title-{chat}").into_boxed_str());
    for (together, hidden) in [(false, false), (false, true), (true, true), (true, false)] {
        enable(&view, cx, together);
        hide_icons(&view, cx, hidden);
        let label = cx.debug_bounds(title).expect("terminal remains listed");
        assert_eq!(cx.debug_bounds(icon).is_none(), hidden);
        assert_eq!(label.left(), cx.debug_bounds(other).unwrap().left());
        assert_eq!(
            sessions.read_with(cx, |s, _| s.shown_for_test()).as_deref(),
            Some(terminal.as_str())
        );
    }
}

#[gpui::test]
fn computer_sidebar_keeps_splits_without_overwriting_the_provider_badge_style(
    cx: &mut TestAppContext,
) {
    use crate::features::agent_bench::{AgentBenchEvent, Edge};
    use crate::features::settings::LeftSidebarCardMark;

    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (sessions, bench) = view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_card_mark = LeftSidebarCardMark::Badge,
                cx,
            )
        });
        (s.agent.sessions.clone(), s.agent.bench.clone())
    });
    let (first, second) = sessions.update_in(cx, |s, w, cx| {
        let first = s.add_saved_session_for_test("First", None);
        let second = s.add_saved_session_for_test("Second", None);
        s.show_for_test(&first, w, cx);
        (first, second)
    });
    cx.run_until_parked();
    let tab = sessions.read_with(cx, |s, _| s.tabs_for_test(&first))[0];
    bench.update(cx, |_, cx| {
        cx.emit(AgentBenchEvent::CardDropped {
            card: second,
            target: tab,
            edge: Edge::Right,
        });
    });
    let map: &str = Box::leak(format!("agent-sidebar-card-mark-minimap-{first}").into_boxed_str());
    let badge: &str = Box::leak(format!("agent-sidebar-card-mark-badge-{first}").into_boxed_str());
    for (together, hidden) in [(false, true), (true, true), (true, false), (false, false)] {
        enable(&view, cx, together);
        hide_icons(&view, cx, hidden);
        assert_eq!(cx.debug_bounds(map).is_some(), hidden);
        assert_eq!(cx.debug_bounds(badge).is_some(), !hidden);
    }
}

#[gpui::test]
fn a_launch_goes_straight_to_the_chat_beside_the_computers(cx: &mut TestAppContext) {
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1180.), px(760.)));
    let first = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let first = sessions.add_saved_session_for_test("Review", None);
            sessions.add_saved_session_for_test("Draft", None);
            cx.notify();
            first
        })
    });
    enable(&view, cx, true);
    let heading = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    let row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    assert!(heading.bottom() <= row.top());
    assert!(cx.debug_bounds("agent-sidebar-rail-header-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-account-footer").is_some());
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
    view.update_in(cx, |s, w, cx| {
        s.agent
            .sidebar
            .update(cx, |side, cx| side.show_card(&first, None, w, cx));
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(first.as_str()));
    });
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(cx.debug_bounds("ade-overview-sash").is_none());
    assert!(cx.debug_bounds("agent-sidebar-device-new-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-device-add").is_none());
    click(cx, "agent-sidebar-device-new-chat");
    assert!(cx.debug_bounds("agent-sidebar-device-draft").is_some());
    let draft = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test());
    enable(&view, cx, false);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-machine-local")
            .is_some()
    );
    assert_eq!(
        view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test()),
        draft
    );
}

#[gpui::test]
fn the_introduction_ends_in_the_chat(cx: &mut TestAppContext) {
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.sidebar_computers = true;
                    p.ade_onboarding_completed = false;
                },
                cx,
            )
        });
    });
    enter_ade_startup(&view, cx);
    assert!(cx.debug_bounds("ade-onboarding-board").is_some());
    assert!(cx.debug_bounds("device-home").is_none());
    view.update_in(cx, |s, w, cx| {
        let ade_intro::Intro::Playing { board, .. } = &s.intro else {
            panic!("missing intro")
        };
        s.intro_message(board.entity_id(), r#"{"action":"finish"}"#, w, cx);
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-onboarding-board").is_none());
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(cx.debug_bounds("launcher-composer-input").is_some());
}

#[gpui::test]
fn device_sidebar_temporarily_replaces_the_dock(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.experimental.left_sidebar_layout = LeftSidebarLayout::Arc,
                cx,
            )
        });
    });
    enable(&view, cx, true);
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(
        cx.debug_bounds("agent-sidebar-grid-machine-local")
            .is_none()
    );
    enable(&view, cx, false);
    assert!(
        cx.debug_bounds("agent-sidebar-grid-machine-local")
            .is_some()
    );
    assert_eq!(
        view.read_with(cx, |s, cx| s
            .prefs
            .store
            .read(cx)
            .state
            .experimental
            .left_sidebar_layout),
        LeftSidebarLayout::Arc
    );
}

pub(super) fn seven_computers(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    use crate::features::cloud::{CatalogState, account};
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    enable(&view, cx, true);
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder =
        std::sync::Arc::new(move |request| {
            if request.path.contains("/projects/") && !request.path.contains("/projects/project-") {
                let projects = (1..=6)
                    .map(|i| {
                        serde_json::json!({
                            "id":format!("project-{i}"), "name":format!("Design Studio {i}"),
                            "org_id":"org-personal", "updated_at":format!("2026-10-0{i}T00:00:00Z")
                        })
                    })
                    .collect::<Vec<_>>();
                return Ok(serde_json::json!({"code":0, "data":projects}));
            }
            // Each of the six answers for itself.
            let project = request
                .path
                .split(['/', '?'])
                .find(|part| part.starts_with("project-"))
                .unwrap_or("project-a")
                .to_owned();
            let answer = base(request)?.to_string().replace("project-a", &project);
            Ok(serde_json::from_str(&answer).unwrap())
        });
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "six hosted computers", &|s, cx| {
        matches!(s.cloud.read(cx).catalog.read(cx).state,
            CatalogState::Ready(ref entries) if entries.len() == 6)
    });
    (view, cx)
}

#[gpui::test]
fn left_sash_reflows_computers_and_chat_titles_before_mouse_up(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    cx.simulate_resize(size(px(1440.), px(960.)));
    let id = view.update(cx, |shell, cx| {
        shell.agent.sessions.update(cx, |sessions, cx| {
            let mut identity = crate::ui::components::ComputerIdentity::local_default();
            identity.name =
                Some("A very long computer name that needs truncation in the sidebar".into());
            sessions.set_computer_identity_local("local".into(), identity, cx);
            let id = sessions.add_saved_session_for_test(
                "A long conversation whose title must shrink while dragging the divider",
                None,
            );
            cx.notify();
            id
        })
    });
    cx.run_until_parked();
    draw(cx);
    let title: &str = Box::leak(format!("agent-sidebar-card-title-{id}").into_boxed_str());
    let bounds = |cx: &mut VisualTestContext| {
        [
            cx.debug_bounds("agent-sidebar-device-local").unwrap(),
            cx.debug_bounds("agent-sidebar-device-new-chat").unwrap(),
            cx.debug_bounds(title).unwrap(),
        ]
    };
    let start = cx.debug_bounds("left-sash").unwrap().center();
    let initial = bounds(cx);
    let saved =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.panes.read(cx).explorer().width);
    let old = saved(cx);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    draw(cx);
    for width in [390., 220., 305., 230.] {
        let moved = point(start.x + px(width - old), start.y);
        cx.simulate_mouse_move(moved, Some(MouseButton::Left), Modifiers::none());
        draw(cx);
        let seam = cx.debug_bounds("left-sash").unwrap().center().x;
        assert!((seam - moved.x).abs() <= px(1.));
        let name = cx.debug_bounds("agent-sidebar-device-title-local").unwrap();
        let light = cx
            .debug_bounds("agent-sidebar-device-status-local")
            .unwrap();
        assert!(light.left() > name.right() && light.left() - name.right() <= px(8.));
        assert!(light.right() < seam - px(crate::theme::metric::TREE_ROW_ACTION_SIZE));
        for (before, live) in initial.into_iter().zip(bounds(cx)) {
            assert!(
                (live.right() - before.right() - (seam - start.x)).abs() <= px(1.),
                "element did not follow the sash at {width}: {before:?} -> {live:?}"
            );
        }
        assert_eq!(saved(cx), old);
    }
    let live = bounds(cx);
    let end = cx.debug_bounds("left-sash").unwrap().center();
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(saved(cx), 230.);
    assert_eq!(bounds(cx), live);
}

#[gpui::test]
fn computer_status_follows_the_name_and_stays_visible_beside_the_menu(cx: &mut TestAppContext) {
    use crate::app::panes::Side;
    use crate::theme::metric;

    let (view, cx) = seven_computers(cx);
    let (launcher, panes) = view.read_with(cx, |s, _| (s.agent.launcher.clone(), s.panes.clone()));
    let row = "agent-sidebar-device-project-3";
    let title = "agent-sidebar-device-title-project-3";
    let status = "agent-sidebar-device-status-project-3";
    let more = "agent-sidebar-device-more-project-3";
    let connecting = |cx: &mut VisualTestContext, busy: bool| {
        launcher.update(cx, |l, cx| {
            let tasks = busy.then(|| ("project-3".to_owned(), 1));
            l.sync_cloud_attempts(tasks.as_slice(), cx);
        });
        cx.run_until_parked();
        draw(cx);
    };
    for width in [220., 283., 380.] {
        panes.update(cx, |p, cx| {
            p.begin_drag(Side::Start, point(px(p.explorer().width), px(100.)), cx);
            p.move_drag(point(px(width), px(100.)), cx);
            p.end_drag(true, cx);
        });
        draw(cx);
        let heading = cx.debug_bounds(row).unwrap();
        let name = cx.debug_bounds(title).unwrap();
        let dot = cx
            .debug_bounds(status)
            .expect("idle computers also have a status");
        assert!(dot.size.width <= px(8.));
        assert_eq!(dot.size.width, dot.size.height);
        connecting(cx, true);
        assert_eq!(cx.debug_bounds(status), Some(dot));
        assert!(
            cx.debug_bounds("agent-sidebar-presence-connecting-project-3")
                .is_some()
        );
        assert_eq!(cx.debug_bounds(title), Some(name));
        let gap = dot.left() - name.right();
        assert!(
            gap > px(0.) && gap <= px(8.),
            "name {name:?}, light {dot:?}"
        );
        if width >= 283. {
            assert!(dot.right() < heading.right() - px(40.));
        }
        assert!((heading.center().y - dot.center().y).abs() <= px(1.));

        cx.simulate_mouse_move(name.center(), None, Modifiers::none());
        draw(cx);
        assert_eq!(cx.debug_bounds(status), Some(dot));
        let button = cx.debug_bounds(more).unwrap();
        let inset = metric::TREE_ROW_ACTION_INSET + metric::TREE_ROW_ACTION_SIZE / 2.;
        assert!((heading.right() - button.center().x - px(inset)).abs() <= px(1.));
        assert!((dot.center().y - button.center().y).abs() <= px(1.));
        assert!(dot.right() <= button.left());
        assert_eq!(cx.debug_bounds(title), Some(name));
        cx.simulate_mouse_move(point(px(600.), px(100.)), None, Modifiers::none());
        draw(cx);
        assert_eq!(cx.debug_bounds(status), Some(dot));
        connecting(cx, false);
        assert_eq!(cx.debug_bounds(status), Some(dot));
        assert!(
            cx.debug_bounds("agent-sidebar-presence-connecting-project-3")
                .is_none()
        );
        assert_eq!(cx.debug_bounds(title), Some(name));
    }

    let before = view.read_with(cx, |s, cx| s.active_context(cx).clone());
    connecting(cx, true);
    let dot = cx.debug_bounds(status).unwrap();
    cx.simulate_mouse_move(dot.center(), None, Modifiers::none());
    draw(cx);
    let button = cx.debug_bounds(more).unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-customize-computer")
            .is_some()
    );
    assert_eq!(
        view.read_with(cx, |s, cx| s.active_context(cx).clone()),
        before
    );
}

#[gpui::test]
fn computer_presence_follows_each_connection_independently_of_navigation(cx: &mut TestAppContext) {
    use po_client::application::computers::cloud::{ComputerState, ComputeStatus, Observation};
    let (view, cx) = seven_computers(cx);
    let (launcher, sidebar) = view.read_with(cx, |s, _| {
        (s.agent.launcher.clone(), s.agent.sidebar.clone())
    });
    let store = cx.update(|_, cx| crate::features::cloud::global_computer_agents(cx));
    store.update(cx, |s, cx| {
        s.lab_set_state(
            "project-1",
            ComputerState::Observed(Observation {
                power: ComputeStatus::Asleep,
                ..Default::default()
            }),
        );
        s.lab_set_state("project-2", ComputerState::Unknown);
        cx.notify();
    });
    sidebar.update(cx, |s, cx| {
        s.set_active_cloud_name(Some("Project 1".into()), cx)
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-presence-online-local")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-sidebar-presence-asleep-project-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-sidebar-presence-unknown-project-2")
            .is_some()
    );
    launcher.update(cx, |l, cx| {
        l.begin_cloud_compute_wake("project-1", cx);
        l.begin_cloud_compute_wake("project-2", cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-presence-connecting-project-1")
            .is_some()
    );
    launcher.update(cx, |l, cx| {
        assert!(l.fail_cloud_prewarm("project-1", "unavailable".into(), cx));
        l.open_cloud_project_for_test("project-2");
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-presence-failed-project-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-sidebar-presence-online-project-2")
            .is_some()
    );
    launcher.update(cx, |l, cx| l.begin_cloud_compute_wake("project-1", cx));
    draw(cx);
    assert!(
        cx.debug_bounds("agent-sidebar-presence-connecting-project-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-sidebar-presence-online-project-2")
            .is_some()
    );
}

#[gpui::test]
fn computer_presence_tracks_remote_and_unopened_cloud_registrations(cx: &mut TestAppContext) {
    use po_client::application::computers::cloud::ComputerState;
    let (_view, cx) = seven_computers(cx);
    // The account fixture normally answers probes with an asleep computer.
    // This one has only a registration and no server-probe result yet.
    let store = cx.update(|_, cx| crate::features::cloud::global_computer_agents(cx));
    store.update(cx, |s, cx| {
        s.lab_set_state("project-4", ComputerState::Unknown);
        cx.notify();
    });
    let directory = cx.update(|_, cx| crate::features::computers::global(cx));
    let peer = "aaaa0000-0000-4111-8111-000000000002";
    let local = "aaaa0000-0000-4111-8111-000000000001";
    for (online, paused, status) in [
        (true, false, "online"),
        (false, false, "offline"),
        (true, true, "paused"),
    ] {
        let catalog = serde_json::json!({"devices": [
            {"id":local, "name":"Local", "platform":"darwin", "state":"active", "online":true},
            {"id":peer, "name":"Desk", "platform":"windows", "state":"active", "online":online, "inbound_paused":paused},
            {"id":"aaaa0000-0000-4111-8111-000000000003", "device_id":"vm:project-4", "name":"Cloud", "platform":"linux", "state":"active", "online":online}
        ]});
        directory.update(cx, |d, cx| {
            d.install_fixture(&catalog, local, cx);
            cx.notify();
        });
        draw(cx);
        let key = format!("agent-sidebar-presence-{status}-{peer}");
        assert!(
            cx.debug_bounds(Box::leak(key.into_boxed_str())).is_some(),
            "{status}"
        );
        let vm = if online {
            "agent-sidebar-presence-online-project-4"
        } else {
            "agent-sidebar-presence-offline-project-4"
        };
        assert!(cx.debug_bounds(vm).is_some(), "missing {vm}");
    }
}

#[gpui::test]
fn seven_computers_stack_in_the_sidebar_and_search_opens_there(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    cx.simulate_resize(size(px(1180.), px(760.)));
    draw(cx);
    let mut devices = vec!["local".to_owned()];
    devices.extend((1..=6).map(|i| format!("project-{i}")));
    let bounds = |cx: &mut VisualTestContext, prefix: &str, device: &str| {
        let key = format!("{prefix}-{device}");
        cx.debug_bounds(Box::leak(key.clone().into_boxed_str()))
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let mut rows = devices
        .iter()
        .map(|d| bounds(cx, "agent-sidebar-device", d))
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
    for pair in rows.windows(2) {
        assert!(pair[0].bottom() <= pair[1].top());
    }
    command(&view, cx, Command::SearchSessions);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("agent-sidebar-search").is_some());
}

#[gpui::test]
fn long_histories_scroll_between_all_seven_fixed_computer_rows(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    cx.simulate_resize(size(px(900.), px(530.)));
    let newest = view.update(cx, |shell, cx| {
        shell.agent.sessions.update(cx, |s, cx| {
            for i in 0..119 {
                s.add_saved_session_for_test(&format!("Local {i}"), None);
            }
            let first = s.add_saved_session_for_test("Local newest", None);
            for i in 0..120 {
                s.insert_saved_cloud_for_test(
                    "project-3",
                    &format!("cloud-{i}"),
                    &format!("Remote {i}"),
                );
            }
            cx.notify();
            first
        })
    });
    cx.run_until_parked();
    draw(cx);
    let headings = |cx: &mut VisualTestContext| {
        let mut rows = vec![cx.debug_bounds("agent-sidebar-device-local").unwrap()];
        for i in 1..=6 {
            let id = Box::leak(format!("agent-sidebar-device-project-{i}").into_boxed_str());
            rows.push(cx.debug_bounds(id).unwrap());
        }
        let top = cx
            .debug_bounds("agent-sidebar-device-new-chat")
            .unwrap()
            .bottom();
        let bottom = cx
            .debug_bounds("agent-sidebar-account-footer")
            .unwrap()
            .top();
        for row in &rows {
            assert!(
                row.top() >= top && row.bottom() <= bottom,
                "heading {row:?} outside {top:?}..{bottom:?}"
            );
        }
        rows
    };
    let name = cx.debug_bounds("agent-sidebar-device-title-local").unwrap();
    let chat = cx
        .debug_bounds(Box::leak(
            format!("agent-sidebar-card-title-{newest}").into_boxed_str(),
        ))
        .unwrap();
    assert!(
        (name.left() - chat.left()).abs() <= px(1.),
        "machine {name:?}, chat {chat:?}"
    );
    assert!(cx.debug_bounds("agent-sidebar-device-new-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-device-add").is_none());
    for current in [0, 3] {
        let rows = headings(cx);
        assert!(rows.iter().enumerate().all(|(i, a)| {
            rows[..i]
                .iter()
                .all(|b| a.top() >= b.bottom() || a.bottom() <= b.top())
        }));
        let frame = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
        assert!(frame.size.height >= px(60.));
        assert!(rows[current].bottom() <= frame.top());
        assert!(
            rows.iter()
                .all(|r| r.bottom() <= frame.top() || r.top() >= frame.bottom())
        );
        for dy in [-450., -10000., 10000.] {
            cx.simulate_event(ScrollWheelEvent {
                position: frame.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            });
            cx.run_until_parked();
            draw(cx);
            assert_eq!(rows, headings(cx));
            assert_eq!(cx.debug_bounds("agent-sidebar-scroll-frame"), Some(frame));
            assert_eq!(cx.debug_bounds("agent-sidebar-row-0").is_some(), dy > 0.);
            if dy == -10000. {
                assert!(
                    cx.debug_bounds("agent-sidebar-row-119").is_some(),
                    "cannot reach end on {current}"
                );
            }
        }
        if current == 0 {
            click(cx, "agent-sidebar-device-project-3");
            assert_eq!(
                view.read_with(cx, |s, cx| s
                    .active_context(cx)
                    .hosted_project()
                    .map(str::to_owned)),
                Some("project-3".to_string())
            );
        }
    }
    let frame = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    cx.simulate_event(ScrollWheelEvent {
        position: frame.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    draw(cx);
    let last = cx
        .debug_bounds("agent-sidebar-row-119")
        .expect("cloud list reaches its end");
    click(cx, "agent-sidebar-device-local");
    assert!(cx.debug_bounds("agent-sidebar-row-0").is_some());
    click(cx, "agent-sidebar-device-project-3");
    assert_eq!(cx.debug_bounds("agent-sidebar-row-119"), Some(last));
    click(cx, "agent-sidebar-device-new-chat");
    let draft = cx.debug_bounds("agent-sidebar-device-draft").unwrap();
    assert!(draft.top() >= frame.top() && draft.bottom() <= frame.bottom());
    assert_eq!(
        view.read_with(cx, |s, cx| s
            .active_context(cx)
            .hosted_project()
            .map(str::to_owned)),
        Some("project-3".to_string())
    );
    cx.simulate_resize(size(px(700.), px(320.)));
    draw(cx);
    let rows = headings(cx);
    for key in [
        "local",
        "project-1",
        "project-2",
        "project-3",
        "project-4",
        "project-5",
        "project-6",
    ] {
        let dot = format!("agent-sidebar-device-status-{key}");
        let row = format!("agent-sidebar-device-{key}");
        let bounds = cx.debug_bounds(Box::leak(row.into_boxed_str())).unwrap();
        let light = cx.debug_bounds(Box::leak(dot.into_boxed_str())).unwrap();
        assert!(
            bounds.contains(&light.center()),
            "status stays in the compact heading for {key}"
        );
    }
    assert!(
        cx.debug_bounds("agent-sidebar-device-title-project-3")
            .is_some()
    );
    assert!(
        rows.iter()
            .enumerate()
            .all(|(i, a)| { rows[..i].iter().all(|b| !a.intersects(b)) })
    );
    assert!(
        cx.debug_bounds("agent-sidebar-scroll-frame")
            .unwrap()
            .size
            .height
            >= px(24.)
    );
}

#[gpui::test]
fn browsing_an_empty_cloud_computer_never_fakes_a_connection(cx: &mut TestAppContext) {
    use crate::app::agent_bench::CloudConnectionState;
    use po_client::application::computers::cloud::{ComputerState, ComputeStatus, Observation};
    let (view, cx) = seven_computers(cx);
    let store = cx.update(|_, cx| crate::features::cloud::global_computer_agents(cx));
    let asleep = |cx: &mut VisualTestContext| {
        store.update(cx, |s, cx| {
            s.lab_set_state(
                "project-3",
                ComputerState::Observed(Observation {
                    power: ComputeStatus::Asleep,
                    ..Default::default()
                }),
            );
            cx.notify();
        });
        draw(cx);
    };
    asleep(cx);
    click(cx, "agent-sidebar-device-project-3");
    assert!(cx.debug_bounds("agent-sidebar-device-empty").is_some());
    // A fresh probe should still reach both views after the draft is mounted.
    asleep(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.files(cx).cloud_opening().is_none());
        let card = s
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .find(|m| m.key == "project-3")
            .unwrap();
        assert_eq!(
            (
                s.agent.launcher.read(cx).cloud_state("project-3"),
                card.connecting
            ),
            (CloudConnectionState::Cold, false),
        );
    });
    assert!(
        cx.debug_bounds("agent-sidebar-presence-asleep-project-3")
            .is_some()
    );
}

#[gpui::test]
fn folding_an_empty_computer_keeps_the_chat_and_reopens_for_new_chat(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    cx.simulate_resize(size(px(900.), px(530.)));
    draw(cx);
    click(cx, "agent-sidebar-device-project-3");
    assert_eq!(
        view.read_with(cx, |s, cx| s
            .active_context(cx)
            .hosted_project()
            .map(str::to_owned)),
        Some("project-3".to_owned())
    );
    let heading = cx.debug_bounds("agent-sidebar-device-project-3").unwrap();
    let empty = cx
        .debug_bounds("agent-sidebar-device-empty")
        .expect("expanded but no saved chats");
    assert!(empty.top() >= heading.bottom());
    assert!(cx.debug_bounds("agent-sidebar-device-draft").is_none());
    let before = view.read_with(cx, |s, cx| {
        assert!(
            !s.modal(cx),
            "browsing an empty computer should not start a cloud workspace"
        );
        assert!(s.files(cx).cloud_opening().is_none());
        s.active_context(cx).clone()
    });
    click(cx, "agent-sidebar-device-project-3");
    assert!(cx.debug_bounds("agent-sidebar-device-empty").is_none());
    assert!(cx.debug_bounds("agent-sidebar-scroll-frame").is_none());
    assert_eq!(
        view.read_with(cx, |s, cx| s.active_context(cx).clone()),
        before
    );
    click(cx, "agent-sidebar-device-project-3");
    assert_eq!(cx.debug_bounds("agent-sidebar-device-empty"), Some(empty));
    click(cx, "agent-sidebar-device-project-3");
    click(cx, "agent-sidebar-device-new-chat");
    assert!(cx.debug_bounds("agent-sidebar-device-draft").is_some());
    assert!(cx.debug_bounds("agent-sidebar-device-empty").is_none());
}

#[gpui::test]
fn selecting_the_same_chat_preserves_navigation_and_measured_rows(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.add_saved_session_for_test("First", None);
            sessions.add_saved_session_for_test("Second", None);
            cx.notify();
        })
    });
    draw(cx);
    click(cx, "agent-sidebar-row-0");
    let before = view.read_with(cx, |s, cx| s.active_context(cx).clone());
    assert!(before.card().is_some());
    let other = cx.debug_bounds("agent-sidebar-row-1").unwrap();
    click(cx, "agent-sidebar-row-0");
    assert_eq!(
        view.read_with(cx, |s, cx| s.active_context(cx).clone()),
        before
    );
    assert_eq!(cx.debug_bounds("agent-sidebar-row-1"), Some(other));
    click(cx, "agent-sidebar-row-1");
    assert_ne!(
        view.read_with(cx, |s, cx| s.active_context(cx).clone())
            .card(),
        before.card()
    );
    assert_eq!(cx.debug_bounds("agent-sidebar-row-1"), Some(other));
}

#[gpui::test]
fn computer_disclosure_shares_space_and_reverses_in_place(cx: &mut TestAppContext) {
    let (view, cx) = seven_computers(cx);
    cx.simulate_resize(size(px(900.), px(530.)));
    let sidebar = view.read_with(cx, |s, _| s.agent.sidebar.clone());
    view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            for i in 0..60 {
                sessions.add_saved_session_for_test(&format!("Local {i}"), None);
                sessions.insert_saved_cloud_for_test(
                    "project-3",
                    &format!("cloud-{i}"),
                    &format!("Cloud {i}"),
                );
            }
            cx.notify();
        })
    });
    cx.run_until_parked();
    draw(cx);
    let initial = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    let end = cx.debug_bounds("agent-sidebar-device-project-1").unwrap();
    let advance = |cx: &mut VisualTestContext, ms| {
        sidebar.update(cx, |s, cx| {
            s.advance_device_disclosure(std::time::Duration::from_millis(ms), cx)
        });
        draw(cx);
    };
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let third = cx.debug_bounds("agent-sidebar-device-project-3").unwrap();
    cx.simulate_click(third.center(), Modifiers::none());
    draw(cx);
    advance(cx, 80);
    let outgoing = cx
        .debug_bounds("agent-sidebar-closing-local")
        .expect("old rows retract");
    let opening = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    assert!(outgoing.size.height > px(0.) && opening.size.height > px(0.));
    assert!((outgoing.size.height + opening.size.height - initial.size.height).abs() <= px(2.));
    assert_eq!(cx.debug_bounds("agent-sidebar-device-project-1"), Some(end));
    let local = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    cx.simulate_click(local.center(), Modifiers::none());
    draw(cx);
    let reopened = cx.debug_bounds("agent-sidebar-scroll-frame").unwrap();
    assert!((reopened.size.height - outgoing.size.height).abs() <= px(1.));
    advance(cx, 300);
    assert_eq!(cx.debug_bounds("agent-sidebar-scroll-frame"), Some(initial));
    assert!(cx.debug_bounds("agent-sidebar-closing-project-3").is_none());
}

#[gpui::test]
fn local_empty_state_folds_without_navigating(cx: &mut TestAppContext) {
    let (view, cx) = setup_grid(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    enable(&view, cx, true);
    let before = view.read_with(cx, |s, cx| s.active_context(cx).clone());
    let empty = cx.debug_bounds("agent-sidebar-device-empty").unwrap();
    click(cx, "agent-sidebar-device-local");
    assert!(cx.debug_bounds("agent-sidebar-device-empty").is_none());
    assert!(cx.debug_bounds("agent-sidebar-scroll-frame").is_none());
    click(cx, "agent-sidebar-device-local");
    assert_eq!(cx.debug_bounds("agent-sidebar-device-empty"), Some(empty));
    assert_eq!(
        view.read_with(cx, |s, cx| s.active_context(cx).clone()),
        before
    );
}
