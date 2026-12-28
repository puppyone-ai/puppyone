//! Process-owned desktop controls. Windows may all go away while the local
//! server link, preferences and system menu remain alive.
use super::{Command, windows};
use crate::{
    features::{cloud::account, computers},
    localization::t as tr,
    platform::tray::{Action, Badge, Menu, Row, Tray},
};
use gpui::*;
use std::time::Duration;

#[derive(Clone, Copy)]
struct Login {
    enabled: bool,
    desktop: bool,
}

struct Background {
    tray: Tray,
    menu: Menu,
    tasks_running: bool,
    login: Option<Login>,
    login_error: Option<&'static str>,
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

fn login_state() -> Option<Login> {
    computers::LocalServerConnection::autostart().map(|entry| Login {
        enabled: entry.enabled(),
        desktop: entry.starts_desktop(),
    })
}

pub fn login_changed(cx: &mut App) {
    if cx.has_global::<Background>() {
        let state = cx.global_mut::<Background>();
        state.login = login_state();
        state.login_error = None;
        refresh(cx);
    }
}

pub fn install(cx: &mut App) -> bool {
    let prefs = windows::shared_preferences(false, cx);
    let link = computers::local_server(cx);
    let sessions = computers::local_remote_sessions(cx);
    let login = login_state();
    let menu = snapshot(login, None, cx);
    let (tx, rx) = async_channel::unbounded();
    let Some(tray) = Tray::install(&menu, tx) else {
        return false;
    };
    cx.set_global(Background {
        tray,
        menu,
        tasks_running: false,
        login,
        login_error: None,
        shutdown: None,
    });
    // Do not suppress the platform fallback until there is a way back in.
    cx.set_quit_mode(QuitMode::Explicit);
    cx.observe(&link, |_, cx| refresh(cx)).detach();
    cx.observe(&sessions, |_, cx| refresh(cx)).detach();
    cx.observe(&prefs, |prefs, cx| {
        if windows::count(cx) == 0 {
            crate::localization::set_current(crate::localization::resolve_preference(
                &prefs.read(cx).state.locale,
                crate::platform::environment::system_languages(),
            ));
            computers::discover(&prefs, false, cx);
        }
        refresh(cx);
    })
    .detach();
    if let Some(account) = account::account(cx) {
        cx.observe(&account, move |_, cx| {
            if windows::count(cx) == 0 {
                computers::discover(&prefs, false, cx);
            }
            refresh(cx);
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

/// Bench observations run inside the Shell update. Read all windows only
/// after that borrow ends, and rebuild native menus only on transitions.
pub(super) fn tasks_changed(cx: &mut App) {
    if cx.has_global::<Background>() {
        cx.defer(|cx| {
            let running = windows::has_running_sessions(cx);
            if cx.global::<Background>().tasks_running != running {
                cx.global_mut::<Background>().tasks_running = running;
                refresh(cx);
            }
        });
    }
}

fn refresh(cx: &mut App) {
    let state = cx.global::<Background>();
    let menu = snapshot(state.login, state.login_error, cx);
    let state = cx.global_mut::<Background>();
    if state.menu != menu {
        state.tray.update(&menu);
        state.menu = menu;
    }
}

fn status_badge(status: Option<&computers::LocalServerStatus>, activity: bool) -> Badge {
    match status {
        Some(s) if s.screen_viewing => Badge::Screen,
        Some(s) if s.paused => Badge::Paused,
        Some(s) if activity || s.tunnels > 0 || !s.running.is_empty() => Badge::Active,
        Some(s) if matches!(s.state.as_str(), "online" | "off") => Badge::Idle,
        _ => Badge::Warning,
    }
}

fn snapshot(login: Option<Login>, error: Option<&str>, cx: &mut App) -> Menu {
    use Row::{Item, Label, Separator};
    let remote = computers::local_remote_sessions(cx);
    let running = remote.read(cx).sessions().iter().any(|s| {
        matches!(
            s.state.as_str(),
            "running" | "needs_answer" | "needs_approval"
        )
    });
    let link = computers::read_link(cx).unwrap();
    let status = link.live_status();
    let recent = link
        .recent_file
        .filter(|(_, at)| at.elapsed() < Duration::from_secs(3));
    let badge = status_badge(status, running || recent.is_some());
    let text = status.map_or_else(
        || tr("hosts.settings.statusUnavailable"),
        |s| computers::connection_status(Some(s)),
    );
    let mut rows = vec![Label(format!("PuppyOne  ·  {text}"))];
    let detail = match badge {
        Badge::Screen => Some(tr("native.tray.screen")),
        Badge::Active => Some(tr(match recent {
            Some((true, _)) => "native.tray.write",
            Some((false, _)) => "native.tray.read",
            None => "native.tray.active",
        })),
        _ => None,
    };
    if let Some(detail) = detail {
        rows.push(Label(detail.into()));
    }
    if cx
        .try_global::<Background>()
        .is_some_and(|b| b.tasks_running)
    {
        rows.push(Label(tr("native.tray.tasks").into()));
    }
    rows.extend([
        Separator,
        Item(tr("native.tray.open").into(), Action::Open, false),
        Item(
            tr("puppytwo.sidebar.newChat").into(),
            Action::NewChat,
            false,
        ),
        Item(
            format!("{}…", tr("puppytwo.inspector.settings")),
            Action::Settings,
            false,
        ),
        Separator,
    ]);
    if let Some(s) = status {
        if s.paused && link.may_share(cx) {
            rows.push(Item(
                tr("native.tray.resume").into(),
                Action::Pause(false),
                false,
            ));
        } else if !s.paused && matches!(s.state.as_str(), "online" | "connecting" | "offline") {
            rows.push(Item(
                tr("native.tray.pause").into(),
                Action::Pause(true),
                false,
            ));
        }
    }
    if let Some(prefs) = windows::preferences(cx) {
        let prefs = prefs.read(cx);
        if prefs.loaded && prefs.error.is_none() {
            let on = prefs.state.run_in_background;
            rows.push(Item(
                tr("native.tray.background").into(),
                Action::Background(!on),
                on,
            ));
        }
    }
    if let Some(login) = login {
        let label = if login.desktop {
            "native.tray.login"
        } else {
            "hosts.settings.startAtLogin"
        };
        rows.push(Item(
            tr(label).into(),
            Action::Login(!login.enabled),
            login.enabled,
        ));
    }
    if let Some(error) = error {
        rows.push(Label(tr(error).into()));
    }
    rows.extend([
        Separator,
        Item(tr("native.tray.quit").into(), Action::Quit, false),
    ]);
    if status.is_some() {
        rows.push(Item(
            format!("{}…", tr("native.tray.stop")),
            Action::StopAndQuit,
            false,
        ));
    }
    Menu {
        tooltip: format!("PuppyOne · {}", detail.unwrap_or(text)),
        badge,
        rows,
    }
}

fn dispatch(action: Action, cx: &mut App) {
    if windows::quitting(cx) {
        return;
    }
    match action {
        Action::Open => windows::reveal_or_create(cx),
        Action::Settings | Action::NewChat => {
            let command = if action == Action::Settings {
                Command::Settings
            } else {
                Command::NewThread
            };
            windows::workspace_command(command, cx);
        }
        Action::Pause(on) => {
            computers::local_server(cx).update(cx, |link, cx| link.set_paused(on, cx));
        }
        Action::Background(on) => {
            if !on && windows::count(cx) == 0 {
                windows::reveal_or_create(cx);
            }
            if let Some(prefs) = windows::preferences(cx) {
                prefs.update(cx, |s, cx| s.change(|p| p.run_in_background = on, cx));
            }
        }
        Action::Login(on) => {
            if let Some(entry) = computers::LocalServerConnection::autostart() {
                let error = computers::start_at_login(&entry, on);
                let state = cx.global_mut::<Background>();
                state.login = login_state();
                state.login_error = error;
                refresh(cx);
            }
        }
        Action::Quit => windows::quit_all(cx),
        Action::StopAndQuit => {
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
                        let Some(stop) = computers::LocalServerConnection::shutdown_on_quit(cx)
                        else {
                            return;
                        };
                        cx.global_mut::<Background>().shutdown = Some(stop);
                        windows::quit_all(cx);
                    });
                }
            })
            .detach();
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/background.rs"]
mod unit_tests;
