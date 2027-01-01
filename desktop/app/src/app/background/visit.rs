//! Opening what the system menu names. The window in front does it, else a new
//! one, which first reads its chats and computers.
use super::super::windows;
use super::overview::Thread;
use crate::platform::tray::DeviceAction;
use gpui::*;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Target {
    NewChat,
    Settings,
    Chat {
        card: String,
        thread: Option<Thread>,
    },
    Device(String, DeviceAction),
    Phone,
}

const RETRY: Duration = Duration::from_millis(200);
const ATTEMPTS: usize = 60;

/// A new window still looking for its target. The next choice replaces it.
struct Looking(#[allow(dead_code)] Task<()>);
impl Global for Looking {}

pub(in crate::app) fn visit(target: Target, cx: &mut App) {
    if cx.has_global::<Looking>() {
        cx.remove_global::<Looking>();
    }
    let projects = windows::projects(cx);
    let found = projects
        .iter()
        .find(|(_, shell)| shell.read(cx).knows(&target, cx))
        .or(projects.first())
        .cloned();
    let Some((handle, shell)) = found.or_else(|| {
        windows::open(windows::last_active_project(cx), cx).ok()?;
        windows::projects(cx).into_iter().next()
    }) else {
        return;
    };
    let shell = shell.downgrade();
    let attempt = move |first: bool, cx: &mut App| {
        handle
            .update(cx, |_, window, cx| {
                if first {
                    window.activate_window();
                }
                shell.update(cx, |s, cx| s.visit(&target, window, cx))
            })
            // A closed window has nothing left to show.
            .map_or(true, |visited| visited.unwrap_or(true))
    };
    let visited = attempt(true, cx);
    cx.activate(true);
    if visited {
        return;
    }
    let looking = cx.spawn(async move |cx| {
        for _ in 0..ATTEMPTS {
            cx.background_executor().timer(RETRY).await;
            if cx.update(|cx| attempt(false, cx)) {
                break;
            }
        }
    });
    cx.set_global(Looking(looking));
}
