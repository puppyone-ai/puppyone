//! Process-owned desktop controls. Windows may all go away while the local
//! server link, preferences and system menu remain alive.
mod glyphs;
mod menu;
pub(in crate::app) mod overview;
pub(in crate::app) mod visit;

pub(in crate::app) use overview::{Chat, Device, Thread};

use super::windows;
use crate::{
    features::{
        cloud::{self, account},
        computers, flags,
        settings::PreferencesStore,
    },
    localization::t as tr,
    platform::tray::{Action, Menu, Tray},
};
use gpui::*;
use overview::Overview;
use std::time::Duration;
use visit::{Target, visit};

/// An Agent at work changes something many times a second.
const SETTLE: Duration = Duration::from_millis(250);

struct Background {
    tray: Tray,
    menu: Menu,
    /// What the menu was made from. With every window closed it is also the
    /// only record of what their chats left for the user.
    overview: Overview,
    /// Whose chats and computers those are.
    account: Option<String>,
    glyphs: glyphs::Glyphs,
    refreshing: Option<Task<()>>,
    // Dropping this subscription cancels the requested stop if saving fails.
    shutdown: Option<Subscription>,
}
impl Global for Background {}

pub fn enabled(cx: &App) -> Option<bool> {
    cx.try_global::<Background>()?;
    Some(windows::preferences(cx)?.read(cx).state.run_in_background)
}

pub fn cancel_quit(cx: &mut App) {
    if cx.has_global::<Background>() {
        cx.global_mut::<Background>().shutdown = None;
    }
}

pub fn install(cx: &mut App) -> bool {
    let prefs = windows::shared_preferences(false, cx);
    let link = computers::local_server(cx);
    let overview = overview::without_windows(&Overview::default(), cx);
    let mut glyphs = glyphs::Glyphs::default();
    let menu = make(&overview, &mut glyphs, cx);
    let (tx, rx) = async_channel::unbounded();
    let Some(tray) = Tray::install(&menu, tx) else {
        return false;
    };
    cx.set_global(Background {
        tray,
        menu,
        overview,
        account: overview::account(cx),
        glyphs,
        refreshing: None,
        shutdown: None,
    });
    // Do not suppress the platform fallback until there is a way back in.
    cx.set_quit_mode(QuitMode::Explicit);
    cx.observe(&link, |_, cx| changed(cx)).detach();
    let directory = computers::global(cx);
    cx.observe(&directory, |_, cx| changed(cx)).detach();
    let feed = computers::server_status_feed(cx);
    cx.observe(&feed, |_, cx| changed(cx)).detach();
    let catalog = cloud::global_catalog(cx);
    cx.observe(&catalog, |_, cx| changed(cx)).detach();
    let memberships = cloud::global_machines(cx);
    cx.observe(&memberships, |_, cx| changed(cx)).detach();
    cx.observe(&prefs, |prefs, cx| {
        if windows::count(cx) == 0 {
            crate::localization::set_current(crate::localization::resolve_preference(
                &prefs.read(cx).state.locale,
                crate::platform::environment::system_languages(),
            ));
            discover(&prefs, cx);
        }
        changed(cx);
    })
    .detach();
    if let Some(account) = account::account(cx) {
        cx.observe(&account, move |_, cx| {
            if windows::count(cx) == 0 {
                discover(&prefs, cx);
            }
            changed(cx);
        })
        .detach();
    }
    cx.spawn(async move |cx| {
        while let Ok(action) = rx.recv().await {
            cx.update(|cx| dispatch(action, cx));
        }
    })
    .detach();
    true
}

/// Started at login there is no window to ask for the account's computers.
fn discover(prefs: &Entity<PreferencesStore>, cx: &mut App) {
    computers::discover(prefs, false, cx);
    let enabled = flags::cloud_enabled(prefs, cx);
    cloud::global_catalog(cx).update(cx, |c, cx| c.ensure(enabled, false, cx));
    cloud::global_machines(cx).update(cx, |m, cx| m.ensure(enabled, true, false, cx));
}

/// Something the menu shows may have changed. Reads every window, so it waits
/// until the update that called it is over, and then for the rest of a burst.
pub(super) fn changed(cx: &mut App) {
    if cx
        .try_global::<Background>()
        .is_none_or(|b| b.refreshing.is_some())
    {
        return;
    }
    let refreshing = cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLE).await;
        cx.update(|cx| {
            cx.global_mut::<Background>().refreshing = None;
            refresh(cx);
        });
    });
    cx.global_mut::<Background>().refreshing = Some(refreshing);
}

fn refresh(cx: &mut App) {
    let account = overview::account(cx);
    let state = cx.global_mut::<Background>();
    let mut glyphs = std::mem::take(&mut state.glyphs);
    let mut last = std::mem::take(&mut state.overview);
    if state.account != account {
        overview::forget_account(&mut last);
    }
    let overview = match overview::from_windows(cx) {
        Some(overview) => overview,
        // A window still reading its chats says nothing yet.
        None => overview::without_windows(&last, cx),
    };
    let menu = make(&overview, &mut glyphs, cx);
    let state = cx.global_mut::<Background>();
    state.glyphs = glyphs;
    state.overview = overview;
    state.account = account;
    if state.menu != menu {
        state.tray.update(&menu);
        state.menu = menu;
    }
}

fn make(overview: &Overview, glyphs: &mut glyphs::Glyphs, cx: &App) -> Menu {
    let link = computers::read_link(cx);
    let access = menu::Access {
        status: link.and_then(|l| l.live_status()),
        may_share: link.is_some_and(|l| l.may_share(cx)),
    };
    menu::menu(overview, access, &mut |agent| glyphs.get(agent))
}

fn dispatch(action: Action, cx: &mut App) {
    if windows::quitting(cx) {
        return;
    }
    match action {
        Action::Open => windows::reveal_or_create(cx),
        Action::NewChat => visit(Target::NewChat, cx),
        Action::Settings => visit(Target::Settings, cx),
        Action::Chat(card) => {
            let chats = &cx.global::<Background>().overview.chats;
            let thread = chats.iter().find(|c| c.card == card).and_then(Chat::id);
            visit(Target::Chat { card, thread }, cx);
        }
        Action::Device(key, action) => visit(Target::Device(key, action), cx),
        Action::Phone => visit(Target::Phone, cx),
        Action::Pause(on) => {
            computers::local_server(cx).update(cx, |link, cx| link.set_paused(on, cx));
        }
        Action::Quit => windows::quit_all(cx),
        Action::StopAndQuit => stop_and_quit(cx),
    }
}

fn stop_and_quit(cx: &mut App) {
    windows::reveal_or_create(cx);
    let Some((handle, _)) = windows::active(cx) else {
        return;
    };
    let Ok(answer) = handle.update(cx, |_, w, cx| {
        w.prompt(
            PromptLevel::Warning,
            tr("native.tray.stop"),
            Some(tr("native.tray.warning")),
            &[
                PromptButton::new(tr("common.action.cancel")),
                PromptButton::new(tr("native.tray.stop")),
            ],
            cx,
        )
    }) else {
        return;
    };
    cx.spawn(async move |cx| {
        if matches!(answer.await, Ok(1)) {
            cx.update(|cx| {
                if windows::quitting(cx) {
                    return;
                }
                let Some(stop) = computers::LocalServerConnection::shutdown_on_quit(cx) else {
                    return;
                };
                cx.global_mut::<Background>().shutdown = Some(stop);
                windows::quit_all(cx);
            });
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/background.rs"]
mod unit_tests;
