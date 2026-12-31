//! Exercise the actual GPUI controls without opening an app, pairing or asking
//! for screen recording permission. Only the opt-in Android test reads AVD frames.
use super::*;
use crate::features::screen::KeepIn;
use crate::platform::iphone::TestPhone;
use crate::platform::attached_devices::iphone_mirroring::{State, fixture_frame};

fn sample(state: State) -> TestPhone {
    TestPhone(
        state,
        (state == State::Streaming).then(|| {
            let mut frame = fixture_frame();
            frame.aperture.phone_shape = true;
            frame
        }),
    )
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
    assert!(cx.debug_bounds("add-device").is_some());
    assert!(cx.debug_bounds("iphone-panel").is_none());
    if state == State::Streaming {
        open_picture(cx);
    }
    (view, cx)
}

fn open_picture(cx: &mut VisualTestContext) {
    assert!(cx.debug_bounds("setup-step-4-done").is_some());
    assert!(cx.debug_bounds("iphone-preview").is_none());
    click_drawer_control(cx, "setup-open");
    assert!(cx.debug_bounds("add-device").is_none());
    assert!(cx.debug_bounds("iphone-panel").is_some());
    assert_no_manual_flow(cx);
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
fn appearance_opt_in_hides_the_entry_and_releases_only_the_session(cx: &mut TestAppContext) {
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
            open_picture(cx);
            assert_local(&view, cx, true);
        }
    }
    set_mirroring(&view, cx, true);
    assert!(cx.debug_bounds("inspector-device-connect").is_none());
    assert!(cx.debug_bounds("inspector-device-iphone").is_some());
    assert!(cx.debug_bounds("iphone-preview").is_none());
}

fn assert_phone_controls_on_right(cx: &mut VisualTestContext) {
    let panel = cx.debug_bounds("iphone-panel").unwrap();
    let preview = cx.debug_bounds("iphone-preview").unwrap();
    let [home, switcher, search] =
        ["iphone-home", "iphone-switcher", "iphone-search"].map(|id| cx.debug_bounds(id).unwrap());
    assert_eq!(preview.top() - panel.top(), px(4.));
    assert_eq!(panel.bottom() - preview.bottom(), px(4.));
    assert!(preview.left() >= panel.left() && search.right() <= panel.right());
    assert!(preview.size.width > px(0.));
    assert_eq!(home.left() - preview.right(), px(8.));
    assert!(home.bottom() < switcher.top() && switcher.bottom() < search.top());
    assert_eq!(home.left(), switcher.left());
    assert_eq!(search.left(), switcher.left());
    assert!((switcher.center().y - preview.center().y).abs() <= px(0.5));
}

#[gpui::test]
fn opening_the_ready_mirror_preserves_the_workspace(cx: &mut TestAppContext) {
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
    assert!(screen.bottom() <= preview.top());
    assert_phone_controls_on_right(cx);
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
fn permission_launch_and_window_discovery_progress_in_the_dialog(cx: &mut TestAppContext) {
    use crate::platform::iphone::{Permissions, TestGrants};
    let (view, cx) = setup_phone(cx, State::Permission);
    assert!(cx.debug_bounds("setup-settings").is_some());
    assert!(cx.debug_bounds("setup-step-2-now").is_some());
    assert!(cx.debug_bounds("setup-step-3-later").is_some());
    assert_local(&view, cx, false);
    for restart in [false, true] {
        cx.update(|_, cx| {
            cx.set_global(TestGrants(
                Permissions {
                    control: true,
                    screen: false,
                },
                restart,
            ))
        });
        system_change(cx, State::Permission);
        assert!(cx.debug_bounds("setup-step-2-done").is_some());
        assert!(cx.debug_bounds("setup-step-3-now").is_some());
        assert_eq!(cx.debug_bounds("setup-restart").is_some(), restart);
        assert_eq!(cx.debug_bounds("setup-settings").is_some(), !restart);
    }
    cx.update(|_, cx| {
        cx.set_global(TestGrants(
            Permissions {
                control: true,
                screen: true,
            },
            false,
        ))
    });
    for state in [
        State::Opening,
        State::Finding,
        State::Waiting,
        State::Ambiguous,
    ] {
        system_change(cx, state);
        assert!(cx.debug_bounds("setup-step-4-now").is_some());
        assert_eq!(
            cx.debug_bounds("setup-retry").is_some(),
            state == State::Waiting
        );
        for id in [
            "setup-settings",
            "setup-open",
            "iphone-preview",
            "inspector-device-iphone",
        ] {
            assert!(cx.debug_bounds(id).is_none(), "premature control: {id}");
        }
        assert_local(&view, cx, false);
    }
    system_change(cx, State::Streaming);
    assert_local(&view, cx, false);
    open_picture(cx);
    assert_local(&view, cx, true);
}

#[gpui::test]
fn escape_or_back_releases_the_wizard_without_adding_a_shortcut(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Finding);
    click_drawer_control(cx, "setup-back");
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("setup-iphone").is_some());
    assert!(cx.debug_bounds("setup-open").is_none());
    assert_local(&view, cx, false);
    click_drawer_control(cx, "setup-iphone");
    assert!(cx.debug_bounds("setup-open").is_some());
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("add-device").is_none());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn rectangular_apple_setup_window_is_not_reported_as_ready(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Finding);
    cx.update(|_, cx| cx.set_global(TestPhone(State::Streaming, Some(fixture_frame()))));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("setup-step-4-now").is_some());
    assert!(cx.debug_bounds("setup-step-4-done").is_none());
    assert_local(&view, cx, false);
    system_change(cx, State::Streaming);
    open_picture(cx);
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
    open_picture(cx);
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert_local(&view, cx, true);
}

#[gpui::test]
fn cancel_during_discovery_rejects_late_first_frame(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Opening);
    click_drawer_control(cx, "setup-close");
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("iphone-panel").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn a_terminal_error_has_one_reconnect_action(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Unavailable);
    assert!(cx.debug_bounds("setup-retry").is_some());
    assert!(cx.debug_bounds("iphone-settings").is_none());
    assert_local(&view, cx, false);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "setup-retry");
    open_picture(cx);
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
    open_picture(cx);
    assert_phone_controls_on_right(cx);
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
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    click_drawer_control(cx, "computers-panel-add");
    let bounds = cx.debug_bounds("add-device").unwrap();
    assert_eq!(bounds.size, size(px(624.), px(440.)));
    for id in ["setup-own", "setup-cloud", "setup-iphone", "setup-android"] {
        assert!(bounds.contains(&cx.debug_bounds(id).unwrap().center()));
    }
    click_drawer_control(cx, "setup-android");
    assert!(cx.debug_bounds("android-setup").is_some());
    click_drawer_control(cx, "setup-back");
    assert!(cx.debug_bounds("setup-iphone").is_some());
    click_drawer_control(cx, "setup-iphone");
    open_picture(cx);
    assert!(cx.debug_bounds("iphone-preview").is_some());
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    let phone = cx.debug_bounds("iphone-preview").unwrap();
    let mac = cx.debug_bounds("computers-panel-tile-local").unwrap();
    assert!(mac.top() >= phone.bottom(), "the Mac waits below its phone");
    let add = cx.debug_bounds("computers-panel-add").unwrap();
    assert_eq!(add.size, mac.size);
    assert_eq!(add.top(), mac.top());
    assert!(add.left() > mac.right());
    assert_local(&view, cx, true);

    click_drawer_control(cx, "computers-panel-tile-local");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    click_drawer_control(cx, "computers-panel-phone");
    assert!(cx.debug_bounds("iphone-preview").is_some());

    assert!(cx.debug_bounds("computers-panel-disconnect").is_none());
    click_drawer_control(cx, "computers-panel-phone-more");
    click_drawer_control(cx, "computers-panel-disconnect");
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
    assert_local(&view, cx, false);
}

/// Computers, the phone, then Add device take the cells one after another.
fn assert_phone_follows_the_computers(cx: &mut VisualTestContext) {
    let mut tiles: Vec<_> = [
        "computers-panel-tile-local",
        "computers-panel-tile-project-1",
        "computers-panel-tile-project-2",
        "computers-panel-tile-project-3",
        "computers-panel-tile-project-4",
        "computers-panel-tile-project-5",
        "computers-panel-tile-project-6",
    ]
    .into_iter()
    .filter_map(|id| cx.debug_bounds(id))
    .collect();
    assert!(tiles.len() >= 6);
    let place = |b: &Bounds<Pixels>| (f32::from(b.top()).round() as i32, f32::from(b.left()) as i32);
    tiles.sort_by_key(place);
    let (left, right) = (
        tiles.iter().map(|b| b.left()).min().unwrap(),
        tiles.iter().map(|b| b.right()).max().unwrap(),
    );
    let mut previous = *tiles.last().unwrap();
    for id in ["computers-panel-phone", "computers-panel-add"] {
        let next = cx.debug_bounds(id).unwrap();
        assert!((next.size.width - tiles[0].size.width).abs() < px(0.5));
        if right - previous.right() > px(1.) {
            assert_eq!(next.top(), previous.top(), "{id} takes the free cell");
            assert!(next.left() > previous.right());
        } else {
            assert!(next.top() >= previous.bottom(), "{id} starts the next row");
            assert!((next.left() - left).abs() < px(0.5));
        }
        previous = next;
    }
}

#[gpui::test]
fn one_page_puts_the_phone_after_the_other_computers(cx: &mut TestAppContext) {
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    set_mirroring(&view, cx, true);
    cx.simulate_resize(size(px(1440.), px(1500.)));
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    let before = cx.debug_bounds("computers-panel-tile-project-1").unwrap();
    click_drawer_control(cx, "computers-panel-add");
    click_drawer_control(cx, "setup-iphone");
    open_picture(cx);
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    click_drawer_control(cx, "computers-panel-tile-local");
    assert_phone_follows_the_computers(cx);
    set_mirroring(&view, cx, false);
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    assert_eq!(
        cx.debug_bounds("computers-panel-tile-project-1")
            .unwrap()
            .size,
        before.size
    );
}

#[gpui::test]
fn control_is_visible_before_the_first_gesture_and_clears_on_grant(cx: &mut TestAppContext) {
    use crate::platform::iphone::{Permissions, TestGrants};
    let (view, cx) = setup_phone(cx, State::Streaming);
    for control in [false, true, false] {
        cx.update(|_, cx| {
            cx.set_global(TestGrants(
                Permissions {
                    screen: true,
                    control,
                },
                false,
            ))
        });
        system_change(cx, State::Streaming);
        assert!(cx.debug_bounds("iphone-preview").is_some());
        assert_eq!(
            cx.debug_bounds("iphone-control-settings").is_some(),
            !control
        );
        assert!(cx.debug_bounds("iphone-settings").is_none());
        assert_local(&view, cx, true);
    }
}

#[gpui::test]
fn two_levels_choose_a_mac_without_launching_another_computers_mirror(cx: &mut TestAppContext) {
    use crate::features::settings::ComputersPanel;
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    let local = "aaaa0000-0000-4111-8111-000000000001";
    let catalog = serde_json::json!({"devices": [
        {"id": local, "name":"Local","platform":"darwin","state":"active","online":true},
        {"id":"aaaa0000-0000-4111-8111-000000000002","name":"Office Mac","platform":"darwin","state":"active","online":true},
        {"id":"aaaa0000-0000-4111-8111-000000000003","name":"Win","platform":"windows","state":"active","online":true}
    ]});
    cx.update(|_, cx| {
        cx.set_global(sample(State::Permission));
        crate::features::computers::global(cx).update(cx, |d, cx| {
            d.install_fixture(&catalog, local, cx);
            cx.notify();
        });
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.computers_panel = ComputersPanel::TwoLevels;
                    p.experimental.iphone_mirroring = true;
                },
                cx,
            )
        })
    });
    cx.simulate_resize(size(px(1440.), px(1100.)));
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    // The wall itself uses the Screen surface. A cancelled setup must
    // leave the same target in view without opening a phone shortcut.
    let prior = view.read_with(cx, |s, cx| s.sidebar.read(cx).look(cx));
    let add = cx.debug_bounds("computers-panel-add").unwrap();
    assert!(
        add.top()
            >= cx
                .debug_bounds("computers-panel-tile-local")
                .unwrap()
                .bottom()
    );
    click_drawer_control(cx, "computers-panel-add");
    click_drawer_control(cx, "setup-iphone");
    assert!(cx.debug_bounds("setup-step-1-now").is_some());
    assert!(cx.debug_bounds("setup-mac-2").is_none());
    click_drawer_control(cx, "setup-mac-1");
    assert!(cx.debug_bounds("setup-settings").is_none());
    click_drawer_control(cx, "setup-mac-0");
    assert!(cx.debug_bounds("setup-settings").is_some());
    click_drawer_control(cx, "setup-change");
    assert!(cx.debug_bounds("setup-step-1-now").is_some());
    click_drawer_control(cx, "setup-close");
    assert!(cx.debug_bounds("computers-panel-wall").is_some());
    view.read_with(cx, |s, cx| {
        assert_eq!(s.sidebar.read(cx).look(cx), prior);
        assert!(!s.sidebar.read(cx).has_local_phone(cx));
    });
}

#[gpui::test]
fn disabling_mirroring_during_setup_drops_the_pending_session(cx: &mut TestAppContext) {
    let (view, cx) = setup_phone(cx, State::Finding);
    set_mirroring(&view, cx, false);
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("add-device").is_none());
    assert!(cx.debug_bounds("iphone-preview").is_none());
    assert_local(&view, cx, false);
}

#[gpui::test]
fn restart_restores_the_wizard_and_busy_windows_can_retry(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(sample(State::Busy));
    });
    set_mirroring(&view, cx, true);
    view.update_in(cx, |s, w, cx| s.resume_iphone_setup(w, cx));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("setup-step-4-now").is_some());
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    click_drawer_control(cx, "setup-retry");
    open_picture(cx);
    assert_local(&view, cx, true);
}

#[gpui::test]
fn phone_takes_the_next_cell_and_returns_to_the_same_place_in_two_levels(cx: &mut TestAppContext) {
    use crate::features::settings::ComputersPanel;
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    cx.update(|_, cx| cx.set_global(sample(State::Streaming)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.computers_panel = ComputersPanel::TwoLevels;
                    p.experimental.iphone_mirroring = true;
                },
                cx,
            )
        })
    });
    cx.simulate_resize(size(px(1440.), px(1500.)));
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    let original = cx.debug_bounds("computers-panel-tile-local").unwrap();
    let add = cx.debug_bounds("computers-panel-add").unwrap();
    assert_eq!(add.size, original.size);
    assert!(
        add.left() > original.right(),
        "use the next cell after seven computers"
    );
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    click_drawer_control(cx, "computers-panel-add");
    click_drawer_control(cx, "setup-iphone");
    open_picture(cx);
    assert_phone_controls_on_right(cx);
    assert_tap_reaches_preview(cx);
    click_drawer_control(cx, "computers-panel-back");
    let mac = cx.debug_bounds("computers-panel-tile-local").unwrap();
    let phone = cx.debug_bounds("computers-panel-phone").unwrap();
    assert_eq!(
        mac, original,
        "adding a phone must not resize or move computers"
    );
    assert_eq!(phone.top(), add.top(), "it takes the cell Add device had");
    assert_eq!(phone.left(), add.left());
    assert_phone_follows_the_computers(cx);
    for width in [320., 535., 640.] {
        super::computers_panel::resize_wall(&view, cx, width);
        assert_phone_follows_the_computers(cx);
    }

    // In a short window the phone may be below the fold. Back should not
    // reset the wall to the first computer.
    cx.simulate_resize(size(px(1180.), px(535.)));
    cx.run_until_parked();
    draw(cx);
    let wall = cx.debug_bounds("computers-panel-wall").unwrap();
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: wall.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    draw(cx);
    let scrolled = cx.debug_bounds("computers-panel-phone").unwrap();
    assert!(wall.contains(&scrolled.center()));
    assert!(cx.debug_bounds("computers-panel-add").unwrap().bottom() <= wall.bottom());
    click_drawer_control(cx, "computers-panel-phone");
    assert!(
        cx.debug_bounds("iphone-preview").is_some(),
        "phone tap should not also open its Mac"
    );
    assert!(cx.debug_bounds("inspector-tab-files").is_none());
    assert_tap_reaches_preview(cx);
    click_drawer_control(cx, "computers-panel-back");
    assert_eq!(cx.debug_bounds("computers-panel-phone"), Some(scrolled));
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: scrolled.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    draw(cx);
    click_drawer_control(cx, "computers-panel-tile-local");
    assert!(cx.debug_bounds("inspector-tab-files").is_some());
}

fn assert_tap_reaches_preview(cx: &mut VisualTestContext) {
    use crate::platform::iphone::{Gesture, TestGestures};
    let center = cx.debug_bounds("iphone-preview").unwrap().center();
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
    // A video refresh between down and up must not invalidate the press.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(32));
    cx.run_until_parked();
    draw(cx);
    cx.simulate_mouse_up(center, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.update(|_, cx| {
        let taps = std::mem::take(&mut cx.default_global::<TestGestures>().0);
        assert!(matches!(taps.as_slice(), [Gesture::Tap { count: 1, .. }]));
    });
}

#[gpui::test]
fn a_system_dialog_replacing_the_phone_disables_gestures(cx: &mut TestAppContext) {
    use crate::platform::iphone::TestGestures;
    let (_view, cx) = setup_phone(cx, State::Streaming);
    cx.update(|_, cx| cx.set_global(TestPhone(State::Streaming, Some(fixture_frame()))));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(80));
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("iphone-control-settings").is_some());
    let center = cx.debug_bounds("iphone-preview").unwrap().center();
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(center, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.update(|_, cx| assert!(cx.default_global::<TestGestures>().0.is_empty()));
    system_change(cx, State::Streaming);
    assert!(cx.debug_bounds("iphone-control-settings").is_none());
    assert_tap_reaches_preview(cx);
}

#[gpui::test]
fn navigation_uses_the_open_phone_only_and_keeps_the_computer_selected(cx: &mut TestAppContext) {
    use crate::platform::iphone::{Gesture, Navigation, TestGestures};
    let (view, cx) = setup_phone(cx, State::Streaming);
    let screen = cx.debug_bounds("iphone-preview").unwrap();
    cx.simulate_event(gpui::PinchEvent {
        position: screen.center(),
        delta: 0.7,
        phase: gpui::TouchPhase::Moved,
        ..Default::default()
    });
    draw(cx);
    let reset = cx.debug_bounds("iphone-reset-zoom").unwrap();
    assert!(reset.left() > screen.right());
    assert!(reset.top() > cx.debug_bounds("iphone-search").unwrap().bottom());
    assert_eq!(cx.debug_bounds("iphone-preview"), Some(screen));
    click_drawer_control(cx, "iphone-reset-zoom");
    assert!(cx.debug_bounds("iphone-reset-zoom").is_none());
    for phase in [
        gpui::TouchPhase::Started,
        gpui::TouchPhase::Moved,
        gpui::TouchPhase::Ended,
    ] {
        cx.simulate_event(ScrollWheelEvent {
            position: screen.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(20.))),
            touch_phase: phase,
            modifiers: Modifiers::none(),
        });
    }
    cx.update(|_, cx| {
        assert_eq!(
            std::mem::take(&mut cx.default_global::<TestGestures>().0),
            vec![Gesture::Begin, Gesture::Change, Gesture::End]
        );
    });
    for (id, action) in [
        ("iphone-home", Navigation::Home),
        ("iphone-switcher", Navigation::Switcher),
        ("iphone-search", Navigation::Search),
    ] {
        let button = cx.debug_bounds(id).unwrap();
        assert!(button.left() > screen.right());
        click_drawer_control(cx, id);
        cx.update(|_, cx| {
            assert_eq!(
                std::mem::take(&mut cx.default_global::<TestGestures>().0),
                vec![Gesture::Navigate(action)]
            );
        });
        assert_local(&view, cx, true);
    }
    system_change(cx, State::Interrupted);
    for id in ["iphone-home", "iphone-switcher", "iphone-search"] {
        assert!(cx.debug_bounds(id).is_none());
    }
}

/// How many pictures of phones are on disk.
fn kept(home: &std::path::Path) -> usize {
    std::fs::read_dir(home.join("phone-stills"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|owner| std::fs::read_dir(owner.path()).into_iter().flatten())
        .count()
}

/// Read a new preference store off disk on each launch. No test phone, open
/// drawer or in-memory session is needed to restore the device entry.
#[gpui::test]
fn a_confirmed_phone_survives_relaunch_without_a_preview_until_disconnected(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::{Preferences, PreferencesStore};
    let dir = tempfile::tempdir().unwrap();
    let mut saved = Preferences::default();
    // Exercise the single-computer drawer across all three launches.
    saved.experimental.sidebar_computers = false;
    saved.experimental.iphone_mirroring = true;
    saved.workspace_view = WorkspaceView::Agent;
    saved.locale = "en".into();
    std::fs::write(
        dir.path().join("preferences.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        bind_keys(cx);
        crate::ui::input::bind_keys(cx);
        cx.set_reduce_motion(true);
        cx.set_global(sample(State::Streaming));
        cx.set_global(KeepIn(dir.path().to_path_buf()));
    });
    for launch in 0..3 {
        if launch == 1 {
            // The system mirror is down. Remembering the card must not depend on a live frame.
            cx.update(|cx| cx.set_global(sample(State::Interrupted)));
        }
        let mut content = None;
        let (_, vcx) = cx.add_window_view(|w, cx| {
            let store = cx.new(|cx| PreferencesStore::isolated(dir.path().to_path_buf(), cx));
            assert!(store.read(cx).loaded);
            let plan = windows::take_launch(cx).plan(true);
            let view = cx.new(|cx| Shell::build(true, store, plan, w, cx));
            content = Some(view.clone());
            gpui_kit::base::Root::new(view, w, cx)
        });
        let view = content.unwrap();
        vcx.run_until_parked();
        draw(vcx);
        view.read_with(vcx, |s, cx| {
            let sidebar = s.sidebar.read(cx);
            assert_eq!(sidebar.has_local_phone(cx), launch == 1, "launch {launch}");
            assert!(sidebar.phone_view(cx).is_none());
            // What it last showed comes back, and goes with the entry.
            assert_eq!(sidebar.phone_last(cx).is_some(), launch == 1);
        });
        assert_eq!(kept(dir.path()), usize::from(launch == 1));
        if launch == 2 {
            break;
        }
        if vcx.debug_bounds("inspector-drawer-header").is_none() {
            command(&view, vcx, Command::ToggleFiles);
        }
        if launch == 0 {
            click_drawer_control(vcx, "inspector-device-connect");
            open_picture(vcx);
            assert_local(&view, vcx, true);
            click_drawer_control(vcx, "inspector-device-computer");
        } else {
            assert!(vcx.debug_bounds("iphone-preview").is_none());
            click_drawer_control(vcx, "inspector-device-iphone");
            assert!(vcx.debug_bounds("add-device").is_none());
            assert!(vcx.debug_bounds("iphone-reconnect").is_some());
            click_drawer_control(vcx, "inspector-computer-more");
            click_drawer_control(vcx, "inspector-menu-disconnect-phone");
            assert_local(&view, vcx, false);
        }
        settle_cloud(&view, vcx, "save the device choice", &|s, cx| {
            s.prefs.store.read(cx).drained()
        });
    }
}

#[gpui::test]
fn iphone_card_follows_the_same_account_but_its_live_session_does_not(cx: &mut TestAppContext) {
    use crate::features::cloud::account;
    use po_client::cloud_access::account::{account_fixture, sign_in_again};
    let (broker, browser) = account_fixture();
    cx.update(|cx| {
        account::install_fixture(broker.clone(), browser, cx);
    });
    let home = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(KeepIn(home.path().to_path_buf())));
    let (view, cx) = setup_phone(cx, State::Streaming);
    assert_local(&view, cx, true);
    click_drawer_control(cx, "inspector-device-computer");
    cx.run_until_parked();
    assert_eq!(kept(home.path()), 1);
    assert!(view.read_with(cx, |s, cx| s.sidebar.read(cx).phone_last(cx).is_some()));
    click_drawer_control(cx, "inspector-device-iphone");
    let previous = view.read_with(cx, |s, cx| s.sidebar.read(cx).preview_target(cx).unwrap());
    for (user, remembered) in [("bob", false), ("alice", true)] {
        sign_in_again(&broker, user);
        settle_cloud(&view, cx, "phone owner", &|_, cx| {
            account::broker_and_binding(cx).is_some_and(|(_, b)| b.user == user)
        });
        view.update_in(cx, |s, w, cx| s.account_changed(w, cx));
        cx.run_until_parked();
        draw(cx);
        assert_local(&view, cx, remembered);
        let current = view.read_with(cx, |s, cx| s.sidebar.read(cx).preview_target(cx));
        assert_eq!(current.is_some(), remembered);
        assert!(current != Some(previous), "queued clicks belong to the prior login");
        assert!(cx.debug_bounds("iphone-preview").is_none());
        assert!(view.read_with(cx, |s, cx| s.sidebar.read(cx).phone_last(cx).is_none()));
        assert_eq!(kept(home.path()), 0, "{user} finds no picture");
    }
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |store, cx| {
            store.change(|p| p.experimental.sidebar_computers = true, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
    if cx.debug_bounds("computers-panel-phone").is_none() {
        command(&view, cx, Command::ToggleRightSidebar);
    }
    assert!(cx.debug_bounds("computers-panel-phone").is_some());
    assert!(cx.debug_bounds("iphone-preview").is_none());
}

#[gpui::test]
fn closing_the_window_keeps_what_the_phone_shows(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(KeepIn(home.path().to_path_buf())));
    let (view, cx) = setup_phone(cx, State::Streaming);
    cx.run_until_parked();
    assert_eq!(kept(home.path()), 0, "nothing is written while it is live");
    drop(view);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(kept(home.path()), 1);
}

#[gpui::test]
fn quitting_keeps_what_the_phone_shows(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(KeepIn(home.path().to_path_buf())));
    let (_view, cx) = setup_phone(cx, State::Streaming);
    cx.cx.update(|cx| cx.shutdown());
    // Written before the app is gone, not by a task that would never run.
    assert_eq!(kept(home.path()), 1);
}

#[gpui::test]
fn windows_share_the_phone_entry_but_only_the_open_drawer_captures(cx: &mut TestAppContext) {
    let (first, first_cx) = setup_phone(cx, State::Streaming);
    let prefs = first.read_with(first_cx, |s, _| s.prefs.store.clone());
    let mut content = None;
    let (_, vcx) = cx.add_window_view(|w, cx| {
        let plan = windows::take_launch(cx).plan(true);
        let view = cx.new(|cx| Shell::build(true, prefs, plan, w, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let second = content.unwrap();
    vcx.run_until_parked();
    draw(vcx);
    if vcx.debug_bounds("inspector-drawer-header").is_none() {
        command(&second, vcx, Command::ToggleFiles);
    }
    assert!(vcx.debug_bounds("inspector-device-iphone").is_some());
    assert!(vcx.debug_bounds("iphone-preview").is_none());
    first.read_with(vcx, |s, cx| {
        assert!(s.sidebar.read(cx).phone_view(cx).is_some());
    });
    click_drawer_control(vcx, "inspector-device-iphone");
    click_drawer_control(vcx, "inspector-computer-more");
    click_drawer_control(vcx, "inspector-menu-disconnect-phone");
    vcx.run_until_parked();
    for view in [first, second] {
        view.read_with(vcx, |s, cx| {
            let sidebar = s.sidebar.read(cx);
            assert!(!sidebar.has_local_phone(cx));
            assert!(sidebar.phone_view(cx).is_none());
            assert!(sidebar.phone_last(cx).is_none());
        });
    }
}

#[gpui::test]
fn attached_devices_use_individual_cards_and_never_open_another_hosts_mirror(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::ComputersPanel;
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    let local = "aaaa0000-0000-4111-8111-000000000001";
    let remote = "aaaa0000-0000-4111-8111-000000000002";
    let apple = "bbbb0000-0000-4111-8111-000000000001";
    let a = "bbbb0000-0000-4111-8111-000000000002";
    let b = "bbbb0000-0000-4111-8111-000000000003";
    let tablet = "bbbb0000-0000-4111-8111-000000000004";
    let catalog = serde_json::json!({"devices": [
        {"id":local, "name":"Local","platform":"darwin","state":"active","online":true},
        {"id":remote, "name":"Office","platform":"darwin","state":"active","online":false,
         "attachments":[
            {"id":apple,"adapter":"apple_mirroring","kind":"phone","name":"iPhone"},
            {"id":a,"adapter":"adb","kind":"phone","name":"Pixel"},
            {"id":b,"adapter":"adb","kind":"phone","name":"Pixel"},
            {"id":tablet,"adapter":"adb","kind":"tablet","name":"Pixel"}]}
    ]});
    cx.update(|_, cx| {
        cx.set_global(sample(State::Streaming));
        crate::features::computers::global(cx).update(cx, |d, cx| {
            d.install_fixture(&catalog, local, cx);
            cx.notify();
        });
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.computers_panel = ComputersPanel::TwoLevels;
                    p.experimental.iphone_mirroring = true;
                },
                cx,
            )
        })
    });
    cx.simulate_resize(size(px(1440.), px(1400.)));
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    let ids = [apple, a, b, tablet]
        .map(|id| &*Box::leak(format!("computers-panel-attached-{remote}-{id}").into_boxed_str()));
    let cards = ids.map(|id| cx.debug_bounds(id).unwrap());
    assert_ne!(cards[1], cards[2]);
    assert_ne!(cards[2], cards[3]);
    assert!(cx.debug_bounds("device-backdrop-tablet").is_some());
    assert!(cx.debug_bounds("computers-panel-phone").is_none());
    for card in cards {
        cx.simulate_click(card.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("iphone-preview").is_none());
        assert!(cx.debug_bounds("add-device").is_none());
        assert!(cx.debug_bounds("computers-panel-wall").is_some());
    }
}

#[gpui::test]
fn android_setup_works_with_apple_mirroring_off(cx: &mut TestAppContext) {
    use crate::features::settings::ComputersPanel;
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.computers_panel = ComputersPanel::TwoLevels;
                    p.experimental.iphone_mirroring = false;
                },
                cx,
            )
        })
    });
    cx.simulate_resize(size(px(1440.), px(1200.)));
    cx.run_until_parked();
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    click_drawer_control(cx, "computers-panel-add");
    click_drawer_control(cx, "setup-android");
    for id in [
        "android-setup",
        "android-refresh",
        "android-pair",
        "android-connect",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    if std::env::var("PUPPYONE_ADB_TEST_AVD").as_deref() != Ok("PuppyAttachments") {
        click_drawer_control(cx, "setup-back");
        click_drawer_control(cx, "setup-close");
        assert!(cx.debug_bounds("android-preview").is_none());
        return;
    }
    // Opt-in with an isolated emulator connected and no physical devices.
    assert!(cx.debug_bounds("android-phone-1").is_none());
    click_drawer_control(cx, "android-phone-0");
    let bounds = cx.debug_bounds("android-preview").expect("Android frame");
    for button in ["android-back", "android-overview", "android-home"] {
        assert!(cx.debug_bounds(button).unwrap().left() >= bounds.right());
    }
    cx.simulate_click(bounds.center(), Modifiers::none());
    for id in ["android-overview", "android-home"] {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(80));
        cx.run_until_parked();
        draw(cx);
        click_drawer_control(cx, id);
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(80));
    cx.run_until_parked();
    draw(cx);
    click_drawer_control(cx, "computers-panel-back");
    let card = view.read_with(cx, |s, cx| {
        let cards = s.sidebar.read(cx).attached_cards(cx);
        assert_eq!(cards.len(), 1);
        assert!(!cards[0].local_preview.unwrap().apple());
        format!("computers-panel-{}", cards[0].key)
    });
    assert!(cx.debug_bounds("android-preview").is_none());
    click_drawer_control(cx, Box::leak(card.into_boxed_str()));
    assert!(cx.debug_bounds("android-preview").is_some());
    // Hiding and restoring the entire side must resume this specific binding.
    let active = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| s.sidebar.read(cx).active_attachment(cx))
    };
    let target = active(cx).expect("active Android target");
    command(&view, cx, Command::ToggleRightSidebar);
    cx.run_until_parked();
    draw(cx);
    assert!(active(cx).is_none());
    assert!(cx.debug_bounds("android-preview").is_none());
    command(&view, cx, Command::ToggleRightSidebar);
    cx.run_until_parked();
    draw(cx);
    assert!(active(cx) == Some(target));
    assert!(cx.debug_bounds("android-preview").is_some());
    assert!(cx.debug_bounds("iphone-preview").is_none());
    click_drawer_control(cx, "computers-panel-phone-more");
    click_drawer_control(cx, "computers-panel-disconnect");
    assert!(cx.debug_bounds("android-preview").is_none());
    assert!(view.read_with(cx, |s, cx| s.sidebar.read(cx).attached_cards(cx).is_empty()));
}

#[gpui::test]
fn same_model_android_phone_and_tablet_resume_by_local_source(cx: &mut TestAppContext) {
    use crate::{
        features::{computers, settings::ComputersPanel},
        platform::attached_devices::adb::Device,
    };
    use po_client::application::computers::attached_devices::{AttachedDevices, Kind};
    let (view, cx) = super::sidebar_computers::seven_computers(cx);
    view.update(cx, |s, cx| {
        let prefs = &s.prefs.store;
        prefs.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.computers_panel = ComputersPanel::TwoLevels;
                    p.experimental.iphone_mirroring = false;
                },
                cx,
            )
        });
        let phone = Device {
            binding: uuid::Uuid::new_v4(),
            name: "Pixel".into(),
            tablet: false,
            usb: true,
            wifi: false,
            ambiguous: false,
        };
        let tablet = Device {
            binding: uuid::Uuid::new_v4(),
            tablet: true,
            ..phone.clone()
        };
        let one = computers::add_android(prefs, &phone, cx).unwrap();
        let two = computers::add_android(prefs, &tablet, cx).unwrap();
        assert!(one != two);
        assert!(
            computers::add_android(
                prefs,
                &Device {
                    usb: false,
                    wifi: true,
                    ..phone.clone()
                },
                cx
            ) == Some(one)
        );
        assert!(
            computers::add_android(
                prefs,
                &Device {
                    ambiguous: true,
                    ..phone
                },
                cx
            )
            .is_none()
        );
        let bytes = serde_json::to_vec(&prefs.read(cx).state.attached_devices).unwrap();
        let book: AttachedDevices = serde_json::from_slice(&bytes).unwrap();
        let scope = computers::AttachmentOwner::current(cx)
            .unwrap()
            .storage_key();
        assert_eq!(book.list(&scope).count(), 2);
        assert_eq!(book.resolve(&scope, one.id), Some(one.source));
        assert_eq!(book.resolve(&scope, two.id), Some(two.source));
        assert_eq!(book.resolve("another-account", one.id), None);
        prefs.update(cx, |p, cx| p.change(|p| p.attached_devices = book, cx));
        let cards = s.sidebar.read(cx).attached_cards(cx);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].kind, Kind::Phone);
        assert_eq!(cards[1].kind, Kind::Tablet);
        assert!(cards[0].local_preview == Some(one));
        assert!(cards[1].local_preview == Some(two));
        prefs.update(cx, |p, cx| {
            p.change(|p| p.attached_devices.remove(&scope, one.id), cx)
        });
        assert!(!one.valid(prefs, cx));
        assert!(two.valid(prefs, cx));
    });
}
