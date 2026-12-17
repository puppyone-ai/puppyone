//! The actual ADE window, not just an isolated titlebar button. The update
//! service uses a loopback feed, a temporary profile and a counting quit hook.
use super::*;
use crate::app::{Command, Shell};
use crate::features::settings::WorkspaceView;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt;

fn window<'a>(
    service: &Entity<Updates>,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Service(service.clone()));
        crate::app::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    let mut shell = None;
    let (_, cx) = cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| Shell::new(w, cx));
        shell = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let view = shell.unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Command::SetWorkspaceView(WorkspaceView::Agent), w, cx)
    });
    draw(cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

#[gpui::test]
fn ready_is_visible_by_the_computer_and_only_the_explicit_action_restarts(cx: &mut TestAppContext) {
    let feed = Feed::new(vec![]);
    let updates = service(&feed, true, cx);
    let (_shell, cx) = window(&updates, cx);
    let computer = cx
        .debug_bounds("toggle-right-sidebar")
        .expect("ADE computer");
    assert!(cx.debug_bounds("ade-update").is_none());
    updates.update(cx, |s, cx| {
        s.publish(
            |st| {
                st.status = Status::Downloaded;
                st.available_version = Some("0.4.5-dev.gb".into());
            },
            cx,
        )
    });
    draw(cx);
    let trigger = cx.debug_bounds("ade-update").expect("ready update in ADE");
    assert!(trigger.right() <= computer.left());
    assert_eq!(cx.debug_bounds("toggle-right-sidebar"), Some(computer));
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-details").is_some());
    click(cx, "ade-update-later");
    assert!(cx.debug_bounds("ade-update-details").is_none());
    assert_eq!(updates.quits(cx), 0);
    click(cx, "ade-update");
    click(cx, "ade-update-restart");
    assert_eq!(updates.quits(cx), 1);
    assert_eq!(
        updates.read_with(cx, |s, _| s.state.status),
        Status::Installing
    );
    assert!(cx.debug_bounds("ade-update-details").is_none());
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-details").is_none());
    assert_eq!(updates.quits(cx), 1);
    cx.update(|_, cx| crate::app::windows::cancel_quit(cx));
    draw(cx);
    click(cx, "ade-update");
    assert!(cx.debug_bounds("ade-update-restart").is_some());
    assert!(feed.requests().is_empty());
}

fn label(cx: &mut VisualTestContext) -> String {
    cx.update(|w, _| {
        assert_eq!(w.find_all("titlebar-update").len(), 1);
        w.find("titlebar-update").label().unwrap().to_string()
    })
}

#[gpui::test]
fn the_menu_offer_download_failure_and_retry_use_one_service(cx: &mut TestAppContext) {
    let v = "0.4.5-dev.gb";
    let feed = Feed::new(vec![
        (feed_file("dev"), feed_for(v, b"expected")),
        (archive_name(v), b"corrupt".to_vec()),
    ]);
    let updates = service(&feed, false, cx);
    let (shell, cx) = window(&updates, cx);
    shell.update_in(cx, |shell, w, cx| {
        shell.command(Command::CheckForUpdates, w, cx)
    });
    settle(&updates, cx, |s| {
        !s.busy && s.state.status == Status::Available
    });
    draw(cx);
    assert!(label(cx).contains(v));
    assert!(cx.pending_prompt().is_none());
    click(cx, "ade-update");
    assert_eq!(feed.requests(), [feed_path("dev")]);
    click(cx, "ade-update-download");
    settle(&updates, cx, |s| !s.busy);
    draw(cx);
    assert_eq!(updates.read_with(cx, |s, _| s.state.status), Status::Error);
    assert!(cx.debug_bounds("ade-update-download").is_none());
    assert!(cx.debug_bounds("ade-update-restart").is_none());
    assert_eq!(
        feed.requests(),
        [feed_path("dev"), format!("/feed/{}", archive_name(v))]
    );
    feed.put(&feed_file("dev"), feed_for("0.4.4-dev.ga", b"same"));
    click(cx, "ade-update-retry");
    settle(&updates, cx, |s| !s.busy);
    draw(cx);
    assert_eq!(feed.requests().len(), 3);
    assert_eq!(
        updates.read_with(cx, |s, _| s.state.status),
        Status::NotAvailable
    );
    assert!(cx.debug_bounds("ade-update").is_none());
    assert!(cx.debug_bounds("ade-update-details").is_none());
    assert_eq!(updates.quits(cx), 0);
}

// Drive the real check, download, digest, temporary bundle verification and
// preparation through the window. The quit hook only counts requests.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_ade_offer_prepares_a_signed_fixture_without_installing_or_restarting(
    cx: &mut TestAppContext,
) {
    let feed = Feed::new(vec![]);
    let updates = Fixture::new(&feed, build_identity::Channel::Stable, "1.4.0", false, cx);
    let archive = updates.prepare_target("1.4.1", cx);
    let name = archive_name("1.4.1");
    feed.put(&feed_file("stable"), feed_for("1.4.1", &archive));
    feed.put(&name, archive);
    let (shell, cx) = window(&updates, cx);
    shell.update_in(cx, |s, w, cx| s.command(Command::CheckForUpdates, w, cx));
    settle(&updates, cx, |s| !s.busy);
    draw(cx);
    click(cx, "ade-update");
    assert_eq!(feed.requests(), [feed_path("stable")]);
    click(cx, "ade-update-download");
    settle(&updates, cx, |s| !s.busy);
    draw(cx);
    assert_eq!(
        updates.read_with(cx, |s, _| s.state.status),
        Status::Downloaded
    );
    assert_eq!(
        feed.requests(),
        [feed_path("stable"), format!("/feed/{name}")]
    );
    assert!(label(cx).contains("1.4.1"));
    assert!(cx.debug_bounds("ade-update-restart").is_some());
    click(cx, "ade-update-later");
    assert_eq!(updates.installed_version(), "1.4.0");
    assert_eq!(updates.quits(cx), 0);
    click(cx, "ade-update");
    click(cx, "ade-update-restart");
    assert_eq!(updates.quits(cx), 1);
    cx.update(|_, cx| crate::app::windows::cancel_quit(cx));
    draw(cx);
    assert_eq!(updates.installed_version(), "1.4.0");
    assert!(label(cx).contains("1.4.1"));
}

#[gpui::test]
fn progress_repaints_with_both_sidebars_open_and_an_open_card_only_offers_restart_when_prepared(
    cx: &mut TestAppContext,
) {
    let feed = Feed::new(vec![]);
    let updates = service(&feed, true, cx);
    let (_view, cx) = window(&updates, cx);
    click(cx, "toggle-right-sidebar");
    assert!(cx.debug_bounds("agent-sidebar").is_some());
    assert!(cx.debug_bounds("toggle-right-sidebar").is_none());
    for percent in [14., 57., 100.] {
        updates.update(cx, |s, cx| {
            s.publish(
                |st| {
                    st.status = Status::Downloading;
                    st.available_version = Some("0.4.5-dev.gb".into());
                    st.progress = Some(Progress {
                        percent,
                        ..Default::default()
                    });
                },
                cx,
            )
        });
        draw(cx);
        assert!(label(cx).contains(&format!("{percent}%")));
        if percent == 14. {
            click(cx, "ade-update");
        }
        assert!(cx.debug_bounds("ade-update-details").is_some());
        assert!(cx.debug_bounds("ade-update-restart").is_none());
    }
    updates.update(cx, |s, cx| s.preparation_finished(Ok(()), cx));
    draw(cx);
    assert!(cx.debug_bounds("ade-update-restart").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("ade-update-details").is_none());
    assert_eq!(updates.quits(cx), 0);
}

#[gpui::test]
fn disabled_current_and_transient_auto_offers_do_not_reserve_space(cx: &mut TestAppContext) {
    let feed = Feed::new(vec![]);
    let updates = service(&feed, true, cx);
    let (_view, cx) = window(&updates, cx);
    for status in [
        Status::Disabled,
        Status::Idle,
        Status::Checking,
        Status::Available,
        Status::NotAvailable,
    ] {
        updates.update(cx, |s, cx| {
            s.publish(
                |st| {
                    st.status = status;
                    st.available_version = Some("0.4.5-dev.gb".into());
                },
                cx,
            )
        });
        draw(cx);
        assert!(cx.debug_bounds("ade-update").is_none(), "{status:?}");
    }
}

#[gpui::test]
fn stale_download_and_restart_actions_cannot_restart_a_newer_offer(cx: &mut TestAppContext) {
    let feed = Feed::new(vec![]);
    let updates = service(&feed, false, cx);
    updates.update(cx, |s, cx| {
        s.publish(
            |st| {
                st.status = Status::Available;
                st.available_version = Some("0.4.5-dev.gb".into());
            },
            cx,
        );
        let download = s.state.clone();
        s.publish(|st| st.status = Status::Downloaded, cx);
        s.update_if_current(&download, cx);
        let restart = s.state.clone();
        s.publish(|st| st.available_version = Some("0.4.6-dev.gc".into()), cx);
        s.update_if_current(&restart, cx);
        assert_eq!(s.state.status, Status::Downloaded);
        assert!(!s.restart_requested);
    });
    cx.run_until_parked();
    assert_eq!(updates.quits(cx), 0);
}
