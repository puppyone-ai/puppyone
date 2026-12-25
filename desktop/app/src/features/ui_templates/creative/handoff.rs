//! The app starts its own child with a private working directory and stdin.
//! A child can ask the app to select a known ID or open the editor. No paths,
//! commands or approvals cross that boundary.
use super::super::{self as templates, studio::workspace};
use gpui::App;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

gpui::actions!(appearance, [QuitAfterAppearance]);

/// Sent only after the child's last window passed the ordinary quit barriers.
/// Closing a window with Cmd-W instead returns to the retained workspace.
pub(crate) fn finished_quitting() {
    request(":quit");
}

static PROMOTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn can_select() -> bool {
    !templates::developer_mode() || PROMOTED.load(Ordering::Acquire)
}

pub(super) fn request(id: &str) {
    if templates::developer_mode()
        && can_select()
        && let Some(file) = std::env::var_os("PUPPYONE_NATIVE_READY")
        && let Some(stage) = PathBuf::from(file).parent()
    {
        let _ = workspace::atomic_write(stage, "select", id.as_bytes());
    }
}

/// Keep the verified, already painted preview when Save becomes Use.
pub(crate) fn promote(cx: &mut App) {
    if !templates::developer_mode() {
        return;
    }
    let first = !PROMOTED.swap(true, Ordering::AcqRel);
    if first {
        templates::global(cx).update(cx, |s, cx| {
            s.refresh_sources(cx);
            cx.notify();
        });
    }
    cx.activate(true);
    if let Some(h) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    {
        let _ = h.update(cx, |_, w, cx| {
            if first
                && std::env::var_os("PUPPYONE_SAVED_APPEARANCE").is_none()
                && let Some((_, editor)) = super::split_bounds(cx)
            {
                let mut size = w.bounds().size;
                size.width += editor.size.width;
                w.resize(size);
            }
            w.activate_window();
            w.refresh();
        });
    }
}
