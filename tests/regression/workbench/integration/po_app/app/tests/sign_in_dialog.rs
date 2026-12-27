//! Unified pre-sign-in dialog (`CloudSignInDialog`, Scheme A): every signed-out
//! sign-in entry point (Header, Place menu, Settings Account, ADE sidebar,
//! New Cloud, Add Computer, Model credits) opens the same 3-slide explainer
//! (`devices`, `control`, `team`) before browser OAuth, while dismissals leave
//! OAuth untouched and completion closes the dialog or runs its continuation.
use super::*;
use po_client::cloud_access::account::{Error as AuthError, SignInControl, sign_in_fixture};
use crate::features::cloud::account::{self, Status};
use core::prelude::v1::test;
use std::{sync::Arc, time::Duration};

struct LocaleGuard;
impl Drop for LocaleGuard {
    fn drop(&mut self) {
        crate::localization::set_current("en");
    }
}

fn signed_out_shell(
    cx: &mut TestAppContext,
) -> (Entity<Shell>, &mut VisualTestContext, Arc<SignInControl>) {
    let (view, cx) = setup(cx);
    let (broker, browser, control) = sign_in_fixture();
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "signed-out account", &|_, cx| {
        account::status(cx) == Some(Status::SignedOut)
    });
    draw(cx);
    (view, cx, control)
}

fn click_selector(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing selector `{selector}`"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

#[gpui::test]
fn header_sign_in_opens_explainer_switches_moments_and_completes_oauth(cx: &mut TestAppContext) {
    let (view, cx, control) = signed_out_shell(cx);
    assert!(cx.debug_bounds("header-sign-in").is_some());
    assert_eq!(control.starts(), 0);

    click_selector(cx, "header-sign-in");
    draw(cx);
    assert_eq!(control.starts(), 0);
    assert!(cx.debug_bounds("cloud-sign-in-dialog").is_some());
    assert!(cx.debug_bounds("cloud-sign-in-carousel").is_some());
    assert!(cx.debug_bounds("cloud-sign-in-dot-devices").is_some());
    assert!(cx.debug_bounds("cloud-sign-in-dot-control").is_some());
    assert!(cx.debug_bounds("cloud-sign-in-dot-team").is_some());
    view.update_in(cx, |s, w, cx| {
        assert!(s.has_dialog("SignIn", cx));
        let dialog = s
            .cloud
            .read(cx)
            .sign_in
            .as_ref()
            .expect("sign-in dialog state");
        assert!(dialog.primary_focused(w));
        assert_eq!(dialog.active_moment(), "devices");
        assert_eq!(dialog.active_title(), "Manage all your devices.");
        assert_eq!(
            dialog.active_body(),
            "Connect your Mac, your PC and your phone. See and drive the agents on every one of them."
        );
    });

    {
        let _guard = LocaleGuard;
        crate::localization::set_current("zh-Hans");
        view.read_with(cx, |s, cx| {
            let dialog = s.cloud.read(cx).sign_in.as_ref().unwrap();
            assert_eq!(dialog.active_title(), "管理你的所有设备。");
            assert_eq!(
                dialog.active_body(),
                "连接你的 Mac、PC 和手机，在一处查看并驱动每一台设备上的 Agent。"
            );
        });
    }

    // Clicking the second pip switches to the synced phone/computer control
    // moment; clicking the third switches to the team cloud computer moment.
    click_selector(cx, "cloud-sign-in-dot-control");
    view.read_with(cx, |s, cx| {
        let dialog = s.cloud.read(cx).sign_in.as_ref().unwrap();
        assert_eq!(dialog.active_moment(), "control");
        assert_eq!(dialog.active_title(), "Control any computer from your phone.");
    });
    {
        let _guard = LocaleGuard;
        crate::localization::set_current("zh-Hans");
        view.read_with(cx, |s, cx| {
            let dialog = s.cloud.read(cx).sign_in.as_ref().unwrap();
            assert_eq!(dialog.active_title(), "用手机操控任意一台电脑。");
        });
    }

    click_selector(cx, "cloud-sign-in-dot-team");
    view.read_with(cx, |s, cx| {
        let dialog = s.cloud.read(cx).sign_in.as_ref().unwrap();
        assert_eq!(dialog.active_moment(), "team");
        assert_eq!(dialog.active_title(), "A cloud computer for your team.");
    });

    // Leaving the carousel lets 4.5s wrap from team -> devices, 4.2s advance to
    // control, while hovering pauses auto-play.
    cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::none());
    draw(cx);
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, _| {
            c.sign_in
                .as_mut()
                .unwrap()
                .advance_for_test(Duration::from_millis(4600));
        });
    });
    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.cloud.read(cx).sign_in.as_ref().unwrap().active_moment(),
            "devices"
        );
    });
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, _| {
            c.sign_in
                .as_mut()
                .unwrap()
                .advance_for_test(Duration::from_millis(4300));
        });
    });
    let carousel = cx
        .debug_bounds("cloud-sign-in-carousel")
        .expect("carousel bounds");
    cx.simulate_mouse_move(carousel.center(), None, Modifiers::none());
    draw(cx);
    view.update(cx, |s, cx| {
        s.cloud.update(cx, |c, _| {
            let dialog = c.sign_in.as_mut().unwrap();
            dialog.advance_for_test(Duration::from_secs(10));
            assert_eq!(dialog.active_moment(), "control");
        });
    });

    // Submitting starts browser OAuth and shows the waiting status indicator.
    click_selector(cx, "cloud-sign-in-primary");
    settle_cloud(&view, cx, "browser sign-in start", &|_, cx| {
        control.starts() == 1 && account::status(cx) == Some(Status::SigningIn)
    });
    assert!(cx.debug_bounds("cloud-sign-in-status").is_some());
    view.read_with(cx, |s, cx| assert!(s.has_dialog("SignIn", cx)));

    // Completing browser sign-in automatically dismisses the explainer.
    control.complete("alice");
    settle_cloud(&view, cx, "account completion", &|s, cx| {
        account::has_account(cx) && !s.has_dialog("SignIn", cx)
    });
    assert!(cx.debug_bounds("cloud-sign-in-dialog").is_none());
    assert!(cx.debug_bounds("header-sign-in").is_none());
}

#[gpui::test]
fn ade_pre_sign_in_uses_the_same_unified_dialog_and_keeps_continuations(cx: &mut TestAppContext) {
    let (view, cx, control) = signed_out_shell(cx);

    // Every ADE pre-sign-in reason renders the unified 3-slide Scheme A dialog.
    for reason in [
        window_cloud::sign_in::Reason::Account,
        window_cloud::sign_in::Reason::NewCloud,
        window_cloud::sign_in::Reason::Model,
        window_cloud::sign_in::Reason::AddComputer,
    ] {
        view.update_in(cx, |s, w, cx| {
            s.cloud
                .update(cx, |c, cx| c.open_ade_sign_in(reason, w, cx));
        });
        draw(cx);
        assert!(cx.debug_bounds("cloud-sign-in-dialog").is_some());
        assert!(cx.debug_bounds("cloud-sign-in-carousel").is_some());
        assert!(cx.debug_bounds("cloud-sign-in-primary").is_some());
        assert!(cx.debug_bounds("cloud-sign-in-sign-up").is_some());
        assert!(cx.debug_bounds("cloud-sign-in-later").is_some());
        click_selector(cx, "cloud-sign-in-later");
        view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
    }

    // AddComputer transitions cleanly to post-sign-in pairing instructions once
    // sign-in completes through the unified dialog.
    view.update_in(cx, |s, w, cx| {
        s.cloud.update(cx, |c, cx| {
            c.open_ade_sign_in(window_cloud::sign_in::Reason::AddComputer, w, cx)
        });
    });
    draw(cx);
    click_selector(cx, "cloud-sign-in-primary");
    settle_cloud(&view, cx, "ade browser sign-in start", &|_, cx| {
        control.starts() == 1 && account::status(cx) == Some(Status::SigningIn)
    });
    control.complete("alice");
    settle_cloud(&view, cx, "ade add computer continuation", &|s, cx| {
        account::has_account(cx) && s.has_dialog("SignIn", cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-sign-in-carousel").is_none());
    assert!(cx.debug_bounds("ade-add-done").is_some());
    click_selector(cx, "ade-add-done");
    view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
}

#[gpui::test]
fn project_menu_sign_in_opens_explainer_and_dismissals_never_start_oauth(cx: &mut TestAppContext) {
    let (view, cx, control) = signed_out_shell(cx);

    command(&view, cx, Command::ProjectMenu);
    draw(cx);
    draw(cx);
    let label = crate::localization::t("cloud.auth.signIn");
    let item_selector: &'static str = Box::leak(format!("menu-item:{label}").into_boxed_str());
    click_selector(cx, item_selector);
    view.read_with(cx, |s, cx| {
        assert!(s.chrome.read(cx).popover.is_none());
        assert!(s.has_dialog("SignIn", cx));
    });
    assert_eq!(control.starts(), 0);

    // "Maybe later" dismisses without touching OAuth.
    click_selector(cx, "cloud-sign-in-later");
    view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
    assert_eq!(control.starts(), 0);

    // Top-right close button dismisses without touching OAuth.
    click_selector(cx, "header-sign-in");
    view.read_with(cx, |s, cx| assert!(s.has_dialog("SignIn", cx)));
    click_selector(cx, "cloud-sign-in-close");
    view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
    assert_eq!(control.starts(), 0);

    // Escape dismisses without touching OAuth.
    click_selector(cx, "header-sign-in");
    view.read_with(cx, |s, cx| assert!(s.has_dialog("SignIn", cx)));
    command(&view, cx, Command::Escape);
    view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
    assert_eq!(control.starts(), 0);

    // Pressing the popup body keeps the dialog open; pressing the backdrop closes it.
    click_selector(cx, "header-sign-in");
    let surface = cx
        .debug_bounds("cloud-sign-in-dialog")
        .expect("dialog surface bounds");
    cx.simulate_click(
        point(surface.origin.x + px(8.), surface.origin.y + px(8.)),
        Modifiers::none(),
    );
    draw(cx);
    view.read_with(cx, |s, cx| assert!(s.has_dialog("SignIn", cx)));
    cx.simulate_click(point(px(6.), px(6.)), Modifiers::none());
    draw(cx);
    view.read_with(cx, |s, cx| assert!(!s.has_dialog("SignIn", cx)));
    assert_eq!(control.starts(), 0);
}

#[gpui::test]
fn oauth_failure_surfaces_error_in_dialog_and_allows_retry(cx: &mut TestAppContext) {
    let (view, cx, control) = signed_out_shell(cx);

    click_selector(cx, "header-sign-in");
    assert!(cx.debug_bounds("cloud-sign-in-error").is_none());

    click_selector(cx, "cloud-sign-in-primary");
    settle_cloud(&view, cx, "first sign-in attempt", &|_, _| {
        control.starts() == 1
    });

    control.fail(AuthError::NoProviders);
    settle_cloud(&view, cx, "sign-in failure", &|_, cx| {
        account::snapshot(cx).is_some_and(|s| s.status == Status::SignedOut && s.error.is_some())
    });
    view.read_with(cx, |s, cx| assert!(s.has_dialog("SignIn", cx)));
    assert!(cx.debug_bounds("cloud-sign-in-status").is_none());
    assert!(cx.debug_bounds("cloud-sign-in-error").is_some());

    // Retrying from the primary button starts a fresh OAuth attempt.
    control.hold();
    click_selector(cx, "cloud-sign-in-primary");
    settle_cloud(&view, cx, "retry sign-in attempt", &|_, cx| {
        control.starts() == 2 && account::status(cx) == Some(Status::SigningIn)
    });
    assert!(cx.debug_bounds("cloud-sign-in-status").is_some());
    assert!(cx.debug_bounds("cloud-sign-in-error").is_none());

    control.complete("alice");
    settle_cloud(&view, cx, "account completion after retry", &|s, cx| {
        account::has_account(cx) && !s.has_dialog("SignIn", cx)
    });
}

#[gpui::test]
fn computer_access_opens_account_then_the_shared_sign_in_dialog(cx: &mut TestAppContext) {
    use crate::features::settings::Page;
    let (view, cx, control) = signed_out_shell(cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        crate::features::flags::open_personal_computers_rollout(cx);
    });
    // The shell fixture installs its broker after constructing Settings.
    let settings = view.read_with(cx, |s, cx| s.dialogs.read(cx).settings.clone());
    settings.update(cx, |s, cx| s.lab_follow_account(cx));
    view.update_in(cx, |s, w, cx| s.open_settings(Page::OtherComputers, w, cx));
    draw(cx);
    click_selector(cx, "computer-access-account");
    view.read_with(cx, |s, cx| {
        assert!(
            s.dialogs
                .read(cx)
                .settings
                .read(cx)
                .page_shown(Page::Account)
        );
        assert!(!s.has_dialog("SignIn", cx));
    });
    assert_eq!(control.starts(), 0);
    click_selector(cx, "account-browser-sign-in");
    assert!(cx.debug_bounds("cloud-sign-in-dialog").is_some());
    assert_eq!(control.starts(), 0);
    click_selector(cx, "cloud-sign-in-primary");
    settle_cloud(&view, cx, "one shared sign-in", &|_, cx| {
        control.starts() == 1 && account::signing_in(cx)
    });
    control.complete("alice");
    settle_cloud(&view, cx, "account back in Settings", &|s, cx| {
        account::has_account(cx) && !s.has_dialog("SignIn", cx)
    });
    view.read_with(cx, |s, cx| assert!(s.has_dialog("Task(Settings)", cx)));
}
