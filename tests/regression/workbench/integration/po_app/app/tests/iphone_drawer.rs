//! Exercise the actual GPUI controls without opening an app, pairing or asking
//! for screen recording permission. No real desktop or phone frames are read.
use super::*;
use crate::platform::iphone::TestPhone;
use crate::platform::iphone_mirroring::{State, fixture_frame};

fn sample(state: State) -> TestPhone {
    TestPhone(state, (state == State::Streaming).then(fixture_frame))
}

fn set_mirroring(view: &Entity<Shell>, cx: &mut VisualTestContext, enabled: bool) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.iphone_mirroring = enabled, cx)
        });
    });
    cx.run_until_parked();
    draw(cx);
}

fn setup_phone(cx: &mut TestAppContext, state: State) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(state));
    });
    set_mirroring(&view, cx, true);
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    let device = cx.debug_bounds("inspector-drawer-header").unwrap();
    let connect = cx.debug_bounds("inspector-device-connect").unwrap();
    let computer = cx.debug_bounds("inspector-device-computer").unwrap();
    assert!(computer.right() <= connect.left() && device.contains(&connect.center()));
    assert!(connect.right() <= cx.debug_bounds("inspector-computer-more").unwrap().left());
    click_drawer_control(cx, "inspector-device-connect");
    assert!(cx.debug_bounds("iphone-panel").is_some());
    assert_no_manual_flow(cx);
    (view, cx)
}

fn assert_no_manual_flow(cx: &mut VisualTestContext) {
    for id in [
        "inspector-tab-files",
        "ade-files-search-toggle",
        "iphone-open",
        "iphone-start",
        "iphone-confirm",
    ] {
        assert!(
            cx.debug_bounds(id).is_none(),
            "unexpected phone control: {id}"
        );
    }
}

fn system_change(cx: &mut VisualTestContext, state: State) {
    cx.update(|_, cx| cx.set_global(sample(state)));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx);
}

fn assert_local(view: &Entity<Shell>, cx: &mut VisualTestContext, remembered: bool) {
    view.read_with(cx, |s, cx| {
        let sidebar = s.sidebar.read(cx);
        assert_eq!(sidebar.has_local_phone(cx), remembered);
        assert_eq!(
            sidebar.active_computer_badge(None, false, cx).has_phone,
            remembered
        );
        assert!(!s.right_shows(Surface::Screen, cx));
        // Files resumes the existing wake policy after disconnect. While the
        // local preview is shown, even a remembered Files surface is inert.
        if !s.right_shows(Surface::Files, cx) {
            assert!(!sidebar.needs_cloud_compute(cx));
        }
        let screen = s.cloud.read(cx).screen.read(cx);
        assert!(screen.bound_machine().is_none() && !screen.has_live_frame());
    });
}

#[gpui::test]
fn appearance_opt_in_controls_the_drawer_and_forgets_live_phones(cx: &mut TestAppContext) {
    use crate::features::settings::Page;
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(State::Streaming));
    });
    cx.simulate_resize(size(px(1440.), px(960.)));
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    for enabled in [true, false] {
        assert_eq!(cx.debug_bounds("iphone-preview").is_some(), !enabled);
        assert!(cx.debug_bounds("inspector-device-connect").is_none());
        view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
        cx.run_until_parked();
        draw(cx);
        let selector = "experimental-switch-iphoneMirroring";
        if cx.debug_bounds(selector).is_none() {
            super::super::appearance_settings::click_appearance(cx, "advanced-style-tools");
        }
        let switch = sidebar_setting(cx, selector);
        cx.simulate_click(switch.center(), Modifiers::none());
        cx.run_until_parked();
        command(&view, cx, Command::Escape);
        cx.run_until_parked();
        draw(cx);
        assert_eq!(
            cx.debug_bounds("inspector-device-connect").is_some(),
            enabled
        );
        assert!(cx.debug_bounds("inspector-device-iphone").is_none());
        assert!(cx.debug_bounds("iphone-panel").is_none());
        assert!(cx.debug_bounds("inspector-tab-files").is_some());
        assert_local(&view, cx, false);
        if enabled {
            click_drawer_control(cx, "inspector-device-connect");
            assert_local(&view, cx, true);
        }
    }
    set_mirroring(&view, cx, true);
    assert!(cx.debug_bounds("inspector-device-connect").is_some());
    assert!(cx.debug_bounds("inspector-device-iphone").is_none());
    assert!(cx.debug_bounds("iphone-preview").is_none());
}

#[gpui::test]
fn one_click_projects_the_first_frame_without_changing_the_workspace(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Streaming);
    let context = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).context().clone());
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert!(cx.debug_bounds("iphone-reconnect").is_none());
    assert!(cx.debug_bounds("iphone-settings").is_none());
    let phone = cx.debug_bounds("inspector-device-iphone").unwrap();
    let resources = cx.debug_bounds("inspector-resource-row").unwrap();
    let screen = cx.debug_bounds("inspector-tab-screen").unwrap();
    assert!(drawer_tab_fill(cx, phone).is_some());
    assert!(phone.bottom() <= resources.top() && resources.contains(&screen.center()));
    let preview = cx.debug_bounds("iphone-preview").unwrap();
    let panel = cx.debug_bounds("iphone-panel").unwrap();
    assert!(screen.bottom() <= preview.top());
    assert_eq!(preview.top() - panel.top(), px(4.));
    assert_eq!(panel.bottom() - preview.bottom(), px(4.));
    assert_eq!(preview.left() - panel.left(), px(8.));
    assert_eq!(panel.right() - preview.right(), px(8.));
    for id in [
        "inspector-tab-files",
        "ade-files-nav-back",
        "ade-files-search-toggle",
        "inspector-expand-screen",
        "iphone-confirm",
    ] {
        assert!(
            cx.debug_bounds(id).is_none(),
            "unavailable phone action {id}"
        );
    }
    assert_local(&view, cx, true);
    assert!(!view.read_with(cx, |s, cx| s.right_shows(Surface::Files, cx)));
    click_drawer_control(cx, "inspector-device-computer");
    assert!(view.read_with(cx, |s, cx| s.right_shows(Surface::Files, cx)));
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-device-iphone").is_some());
    assert!(cx.debug_bounds("ade-files-search-toggle").is_some());
    click_drawer_control(cx, "inspector-device-iphone");
    assert!(cx.debug_bounds("iphone-preview").is_some());
    click_drawer_control(cx, "inspector-computer-identity");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("toggle-right-sidebar-local").is_some());
    assert_local(&view, cx, true);
    click_drawer_control(cx, "toggle-right-sidebar");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    click_drawer_control(cx, "inspector-device-iphone");
    click_drawer_control(cx, "inspector-computer-more");
    assert!(cx.debug_bounds("inspector-menu-history").is_none());
    assert!(cx.debug_bounds("inspector-menu-settings").is_none());
    click_drawer_control(cx, "inspector-menu-disconnect-phone");
    assert_local(&view, cx, false);
    assert!(cx.debug_bounds("inspector-device-connect").is_some());
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.sessions.read(cx).context(), &context)
    });
}

#[gpui::test]
fn permission_launch_and_window_discovery_resume_without_more_clicks(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Permission);
    assert!(cx.debug_bounds("iphone-settings").is_some());
    assert!(cx.debug_bounds("iphone-view-grant").is_some());
    assert!(cx.debug_bounds("iphone-control-grant").is_some());
    assert!(cx.debug_bounds("iphone-reconnect").is_none());
    assert_local(&view, cx, false);
    for state in [
        State::Opening,
        State::Finding,
        State::Waiting,
        State::Ambiguous,
    ] {
        system_change(cx, state);
        assert_no_manual_flow(cx);
        assert!(cx.debug_bounds("iphone-connecting").is_some());
        for id in [
            "iphone-settings",
            "iphone-reconnect",
            "iphone-preview",
            "inspector-tab-screen",
            "inspector-resource-row",
        ] {
            assert!(cx.debug_bounds(id).is_none(), "premature control: {id}");
        }
        assert_local(&view, cx, false);
    }
    system_change(cx, State::Streaming);
    assert_no_manual_flow(cx);
    for id in [
        "iphone-preview",
        "inspector-device-iphone",
        "inspector-tab-screen",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id} on first frame");
    }
    assert_local(&view, cx, true);
}

#[gpui::test]
fn an_empty_or_unverified_sample_cannot_announce_a_phone(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Finding);
    for sample in [
        TestPhone(State::Ambiguous, Some(fixture_frame())),
        TestPhone(State::Streaming, None),
    ] {
        cx.update(|_, cx| cx.set_global(sample));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(900));
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("iphone-preview").is_none());
        assert_local(&view, cx, false);
    }
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert_local(&view, cx, true);
}

#[gpui::test]
fn cancel_during_discovery_rejects_late_first_frame(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Opening);
    click_drawer_control(cx, "inspector-computer-more");
    click_drawer_control(cx, "inspector-menu-disconnect-phone");
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn a_terminal_error_has_one_reconnect_action(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Unavailable);
    assert!(cx.debug_bounds("iphone-reconnect").is_some());
    assert!(cx.debug_bounds("iphone-settings").is_none());
    assert_local(&view, cx, false);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "iphone-reconnect");
    assert_no_manual_flow(cx);
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert_local(&view, cx, true);
}

#[gpui::test]
fn interruption_blanks_the_frame_and_home_releases_the_preview(cx: &mut TestAppContext) {
    cx.update(crate::features::flags::enable_overview_fixture);
    let (view, cx) = setup_phone(cx, State::Streaming);
    cx.update(|_, cx| cx.set_global(sample(State::Interrupted)));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(50));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("iphone-reconnect").is_some());
    assert_local(&view, cx, true);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "iphone-reconnect");
    assert!(cx.debug_bounds("iphone-preview").is_some());
    command(&view, cx, Command::ToggleOverview);
    draw(cx);
    assert!(cx.debug_bounds("ade-overview-grid").is_some());
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(!view.read_with(cx, |s, cx| s.sidebar.read(cx).needs_cloud_compute(cx)));
}

#[gpui::test]
fn narrow_drawer_keeps_device_actions_and_separates_phone_from_file_controls(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_phone(cx, State::Finding);
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| {
            let mut stored = p.stored();
            stored.right_width = 320.;
            p.restore(stored, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
    let check = |cx: &mut VisualTestContext, phone: &'static str| {
        let row = cx.debug_bounds("inspector-drawer-header").unwrap();
        let computer = cx.debug_bounds("inspector-device-computer").unwrap();
        let device = cx.debug_bounds(phone).unwrap();
        let more = cx.debug_bounds("inspector-computer-more").unwrap();
        let close = cx.debug_bounds("inspector-computer-identity").unwrap();
        assert!(computer.left() >= row.left() && computer.right() <= device.left());
        assert!(device.size.width > px(34.) && device.right() <= more.left());
        assert!(more.right() <= close.left() && close.right() <= row.right());
        assert!((computer.center().y - device.center().y).abs() <= px(0.5));
        assert!((more.center().y - device.center().y).abs() <= px(0.5));
    };
    check(cx, "inspector-device-connect");
    system_change(cx, State::Streaming);
    check(cx, "inspector-device-iphone");
    click_drawer_control(cx, "inspector-device-computer");
    check(cx, "inspector-device-iphone");
    let row = cx.debug_bounds("inspector-resource-row").unwrap();
    assert!(cx.debug_bounds("inspector-tab-screen").is_none());
    for item in [
        "inspector-tab-files",
        "ade-files-nav-back",
        "ade-files-nav-forward",
        "ade-files-search-toggle",
    ] {
        let btn = cx.debug_bounds(item).unwrap();
        assert!(row.contains(&btn.center()));
    }
}

#[gpui::test]
fn a_new_login_clears_both_the_preview_and_the_shortcut(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use po_client::cloud_access::account::account_fixture;
    let (view, cx) = setup_phone(cx, State::Streaming);
    assert_local(&view, cx, true);
    let (broker, browser) = account_fixture();
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "account binding", &|_, cx| {
        account::broker_and_binding(cx).is_some()
    });
    view.update_in(cx, |s, w, cx| s.account_changed(w, cx));
    cx.run_until_parked();
    draw(cx);
    assert_local(&view, cx, false);
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-device-iphone").is_none());
    assert!(cx.debug_bounds("inspector-device-connect").is_some());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
}

#[gpui::test]
fn switching_local_projects_releases_the_capture_and_keeps_the_mac_shortcut(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_phone(cx, State::Streaming);
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "local destination", &|s, cx| {
        s.workspace_root(cx).as_ref() == Some(&root)
    });
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-device-iphone").is_some());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, true);
}

#[gpui::test]
fn sidebar_computers_phone_shortcut_enters_the_local_drawer_before_mirroring(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(State::Streaming));
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.sidebar_computers = true, cx)
        });
    });
    view.update_in(cx, |s, w, cx| s.show_overview(w, cx));
    draw(cx);
    assert!(cx.debug_bounds("device-home-phone").is_none());
    set_mirroring(&view, cx, true);
    let screen = cx.debug_bounds("ade-overview-screen-local").unwrap();
    let phone = cx.debug_bounds("device-home-phone").unwrap();
    assert!(screen.contains(&phone.center()));
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert_local(&view, cx, false);
    click_drawer_control(cx, "device-home-phone");
    assert!(cx.debug_bounds("device-home").is_none());
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert_local(&view, cx, true);
    view.update_in(cx, |s, w, cx| s.show_overview(w, cx));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("device-home-phone").is_some());
    set_mirroring(&view, cx, false);
    assert!(cx.debug_bounds("device-home-phone").is_none());
    assert_local(&view, cx, false);
}

/// On the right side a phone is one more device: it takes the large place, and
/// gives it back to its computer when it is disconnected.
#[gpui::test]
fn a_phone_is_one_of_the_devices_on_the_right_side(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(State::Streaming));
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.sidebar_computers = true, cx)
        });
    });
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    set_mirroring(&view, cx, true);
    assert!(cx.debug_bounds("inspector-device-connect").is_none());
    click_drawer_control(cx, "computers-panel-phone");
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    let phone = cx.debug_bounds("iphone-preview").unwrap();
    let mac = cx.debug_bounds("computers-panel-tile-local").unwrap();
    assert!(mac.top() >= phone.bottom(), "the Mac waits below its phone");
    assert_local(&view, cx, true);

    click_drawer_control(cx, "computers-panel-tile-local");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    click_drawer_control(cx, "computers-panel-phone");
    assert!(cx.debug_bounds("iphone-preview").is_some());

    click_drawer_control(cx, "computers-panel-disconnect");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn control_is_visible_before_the_first_gesture_and_clears_on_grant(cx: &mut TestAppContext) {
    use crate::platform::iphone::{Permissions, TestGrants};
    let (view, cx) = setup_phone(cx, State::Permission);
    for control in [false, true, false] {
        cx.update(|_, cx| cx.set_global(TestGrants(Permissions { screen: true, control }, false)));
        system_change(cx, State::Streaming);
        assert!(cx.debug_bounds("iphone-preview").is_some());
        assert_eq!(cx.debug_bounds("iphone-control-settings").is_some(), !control);
        assert!(cx.debug_bounds("iphone-settings").is_none());
        assert_local(&view, cx, true);
    }
}
