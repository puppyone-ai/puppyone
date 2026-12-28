//! Exercise the actual Appearance switch and the two destinations it controls.
use super::*;
use crate::features::settings::{LeftSidebarLayout, Page, Preferences};

fn click(cx: &mut VisualTestContext, selector: &str) {
    let b = cx
        .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

fn setup_default(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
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

fn enable(view: &Entity<Shell>, cx: &mut VisualTestContext, enabled: bool) {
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

#[gpui::test]
fn appearance_switch_round_trips_without_overwriting_the_current_layout(cx: &mut TestAppContext) {
    let (view, cx) = setup_default(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(960.)));
    let selector = "experimental-switch-sidebarComputers";
    let initial = view.read_with(cx, |s, cx| {
        let prefs = &s.prefs.store.read(cx).state;
        assert!(!prefs.experimental.sidebar_computers);
        let mut legacy = serde_json::to_value(prefs).unwrap();
        legacy["experimental"]
            .as_object_mut()
            .unwrap()
            .remove("sidebar_computers");
        let legacy: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(!legacy.experimental.sidebar_computers);
        s.agent.sessions.read(cx).shown_for_test()
    });
    assert!(cx.debug_bounds("agent-sidebar-computer-grid").is_some());
    for enabled in [true, false] {
        view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds(selector).is_none() {
            super::super::appearance_settings::click_appearance(cx, "advanced-style-tools");
        }
        let switch = sidebar_setting(cx, selector);
        cx.simulate_click(switch.center(), Modifiers::none());
        cx.run_until_parked();
        command(&view, cx, Command::Escape);
        cx.run_until_parked();
        draw(cx);
        view.read_with(cx, |s, cx| {
            let prefs = &s.prefs.store.read(cx).state;
            assert_eq!(prefs.experimental.sidebar_computers, enabled);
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
        assert_eq!(cx.debug_bounds("agent-sidebar-overview").is_some(), enabled);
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
fn device_home_opens_each_chat_and_returns_to_the_same_workspace(cx: &mut TestAppContext) {
    let (view, cx) = setup_default(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1180.), px(760.)));
    let (first, second) = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let first = sessions.add_saved_session_for_test("Review", None);
            let second = sessions.add_saved_session_for_test("Draft", None);
            cx.notify();
            (first, second)
        })
    });
    enable(&view, cx, true);
    let heading = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    let row = cx.debug_bounds("agent-sidebar-row-0").unwrap();
    assert!(heading.bottom() <= row.top());
    assert!(cx.debug_bounds("agent-sidebar-rail-header-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-account-footer").is_some());
    enter_ade_startup(&view, cx);
    let wall = cx
        .debug_bounds("device-home")
        .expect("device home at launch");
    assert_eq!(wall.left(), px(0.));
    assert_eq!(wall.size.width, px(1180.));
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_none());
    assert!(cx.debug_bounds("agent-sidebar-account-footer").is_some());
    assert!(cx.debug_bounds("launcher-composer-input").is_none());
    let preview = cx.debug_bounds("ade-overview-screen-local").unwrap();
    for id in [&first, &second] {
        let selector = Box::leak(format!("device-chat-{id}").into_boxed_str());
        assert!(cx.debug_bounds(selector).unwrap().top() > preview.bottom());
    }
    click(cx, &format!("device-chat-{first}"));
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open());
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(first.as_str()));
    });
    assert!(cx.debug_bounds("agent-sidebar-device-local").is_some());
    assert!(cx.debug_bounds("ade-overview-sash").is_none());
    click(cx, "agent-sidebar-device-new-local");
    assert!(cx.debug_bounds("agent-sidebar-device-draft").is_some());
    let draft = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test());
    click(cx, "agent-sidebar-overview");
    assert!(cx.debug_bounds("device-home").is_some());
    click(cx, "ade-overview-name-local");
    assert_eq!(
        view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test()),
        draft
    );
    click(cx, "agent-sidebar-overview");
    enable(&view, cx, false);
    assert!(cx.debug_bounds("device-home").is_none());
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
fn device_home_respects_onboarding_and_handles_an_empty_machine(cx: &mut TestAppContext) {
    let (view, cx) = setup_default(cx);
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
    assert!(cx.debug_bounds("device-home").is_some());
    click(cx, "device-home-new-local");
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(cx.debug_bounds("agent-sidebar-device-draft").is_some());
    click(cx, "agent-sidebar-overview");
    click(cx, "ade-overview-screen-local");
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(view.read_with(cx, |s, cx| s.right_shows(Surface::Files, cx)));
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

#[gpui::test]
fn seven_computers_reflow_and_search_returns_to_the_sidebar(cx: &mut TestAppContext) {
    use crate::features::cloud::{CatalogState, account};
    let (view, cx) = setup_default(cx);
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
            base(request)
        });
    let (broker, browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "six hosted computers", &|s, cx| {
        matches!(s.cloud.read(cx).catalog.read(cx).state,
            CatalogState::Ready(ref entries) if entries.len() == 6)
    });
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
    click(cx, "agent-sidebar-overview");
    for (w, h, cols) in [(1180., 760., 4), (890., 660., 3), (700., 530., 2)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        draw(cx);
        let cards = devices
            .iter()
            .map(|d| bounds(cx, "ade-overview-screen", d))
            .collect::<Vec<_>>();
        let first = cards[0];
        assert_eq!(
            cards.iter().filter(|b| b.top() == first.top()).count(),
            cols
        );
        for (i, card) in cards.iter().enumerate() {
            assert!(card.left() >= px(0.) && card.right() <= px(w));
            assert!((card.size.width - first.size.width).abs() <= px(1.));
            assert!(cards[..i].iter().all(|b| !card.intersects(b)));
        }
    }
    command(&view, cx, Command::SearchSessions);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(cx.debug_bounds("agent-sidebar-search").is_some());
}
