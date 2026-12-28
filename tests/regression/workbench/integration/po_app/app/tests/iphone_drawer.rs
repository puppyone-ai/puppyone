//! Exercise the actual GPUI controls without opening an app, pairing or asking
//! for screen recording permission. No real desktop or phone frames are read.
use super::*;
use crate::app::right_sidebar::TestPhone;
use crate::platform::iphone_mirroring::{State, fixture_frame};

fn sample(state: State) -> TestPhone {
    TestPhone(state, (state == State::Streaming).then(fixture_frame))
}

fn setup_phone(cx: &mut TestAppContext, state: State) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(state));
    });
    command(&view, cx, Command::ToggleFiles);
    draw(cx);
    let device = cx.debug_bounds("inspector-drawer-header").unwrap();
    let connect = cx.debug_bounds("inspector-device-connect").unwrap();
    let computer = cx.debug_bounds("inspector-device-computer").unwrap();
    assert!(computer.right() <= connect.left() && device.contains(&connect.center()));
    assert!(connect.right() <= cx.debug_bounds("inspector-computer-more").unwrap().left());
    click_drawer_control(cx, "inspector-device-connect");
    for id in [
        "inspector-resource-row",
        "inspector-tab-files",
        "inspector-tab-screen",
        "ade-files-search-toggle",
        "iphone-confirm",
        "iphone-preview",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "{id} leaked into setup");
    }
    assert!(cx.debug_bounds("iphone-open").is_some());
    assert!(cx.debug_bounds("iphone-start").is_some());
    (view, cx)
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
fn confirmation_is_explicit_and_switching_does_not_navigate_the_workspace(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Streaming);
    let context = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).context().clone());
    click_drawer_control(cx, "iphone-start");
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert!(cx.debug_bounds("iphone-confirm").is_some());
    assert!(cx.debug_bounds("inspector-device-iphone").is_none());
    assert_local(&view, cx, false);
    click_drawer_control(cx, "iphone-confirm");
    let phone = cx.debug_bounds("inspector-device-iphone").unwrap();
    let resources = cx.debug_bounds("inspector-resource-row").unwrap();
    let screen = cx.debug_bounds("inspector-tab-screen").unwrap();
    assert!(drawer_tab_fill(cx, phone).is_some());
    assert!(phone.bottom() <= resources.top() && resources.contains(&screen.center()));
    assert!(screen.bottom() <= cx.debug_bounds("iphone-preview").unwrap().top());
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
fn wrong_window_interruption_and_late_frames_cannot_confirm_or_revive_a_phone(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup_phone(cx, State::WrongWindow);
    click_drawer_control(cx, "iphone-start");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("iphone-confirm").is_none());
    assert_local(&view, cx, false);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "iphone-start");
    assert!(cx.debug_bounds("iphone-preview").is_some());
    cx.update(|_, cx| cx.set_global(sample(State::Interrupted)));
    click_drawer_control(cx, "iphone-confirm");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert_local(&view, cx, false);
    cx.update(|_, cx| cx.set_global(sample(State::Finding)));
    click_drawer_control(cx, "iphone-start");
    click_drawer_control(cx, "inspector-computer-more");
    click_drawer_control(cx, "inspector-menu-disconnect-phone");
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn interruption_blanks_the_frame_and_home_releases_the_preview(cx: &mut TestAppContext) {
    cx.update(crate::features::flags::enable_overview_fixture);
    let (view, cx) = setup_phone(cx, State::Streaming);
    click_drawer_control(cx, "iphone-start");
    click_drawer_control(cx, "iphone-confirm");
    cx.update(|_, cx| cx.set_global(sample(State::Interrupted)));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(50));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("iphone-start").is_some());
    assert_local(&view, cx, true);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "iphone-start");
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
    let (view, cx) = setup_phone(cx, State::Streaming);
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
    click_drawer_control(cx, "iphone-start");
    click_drawer_control(cx, "iphone-confirm");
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
    click_drawer_control(cx, "iphone-start");
    click_drawer_control(cx, "iphone-confirm");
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
    click_drawer_control(cx, "iphone-start");
    click_drawer_control(cx, "iphone-confirm");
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
