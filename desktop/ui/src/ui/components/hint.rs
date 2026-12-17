//! `DesktopTooltipLayer`'s keyboard half. A control's hint opens when the
//! keyboard moves focus onto it — not when a pointer press does — below the
//! control, and stays while it keeps that focus. Escape dismisses it until
//! focus moves on. Hover hints are GPUI's own (`tooltip`). An open hint is
//! the control's AccessKit tooltip, named by its text (`role="tooltip"`).
use super::surface::child_id;
use gpui::{prelude::*, *};
use std::collections::HashMap;

/// Per window, the focus whose hint Escape dismissed.
#[derive(Default)]
struct Dismissed(HashMap<WindowId, WeakFocusHandle>);
impl Global for Dismissed {}

/// Escape dismisses the focused control's hint; focus moving on forgets
/// that.
pub fn bind(cx: &mut App) {
    cx.observe_keystrokes(|event, window, cx| {
        let id = window.window_handle().window_id();
        let focused = window.focused(cx);
        let dismissed = &mut cx.default_global::<Dismissed>().0;
        if event.keystroke.key == "escape" {
            if let Some(focused) = focused {
                dismissed.insert(id, focused.downgrade());
                window.refresh();
            }
        } else if dismissed
            .get(&id)
            .is_some_and(|held| held.upgrade() != focused)
        {
            dismissed.remove(&id);
        }
    })
    .detach();
}

/// Whether `focus`'s hint is open: the keyboard moved focus there, and
/// Escape has not dismissed it.
pub(super) fn open(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window)
        && window.last_input_was_keyboard()
        && !cx.try_global::<Dismissed>().is_some_and(|dismissed| {
            dismissed
                .0
                .get(&window.window_handle().window_id())
                .and_then(WeakFocusHandle::upgrade)
                .is_some_and(|held| held == *focus)
        })
}

/// `id`'s hint `text` (with optional `shortcut`), below it on the overlay
/// layer; the hint is the same product tooltip view a hover opens.
pub(super) fn below(
    id: &ElementId,
    text: SharedString,
    shortcut: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let shown = window.use_keyed_state(child_id(id, "focus-hint"), cx, |_, _| {
        None::<(SharedString, Option<SharedString>, AnyView)>
    });
    let view = match shown
        .read(cx)
        .as_ref()
        .filter(|(was, was_shortcut, _)| *was == text && *was_shortcut == shortcut)
    {
        Some((_, _, view)) => view.clone(),
        None => {
            let instant = cx.reduce_motion();
            let view = super::tooltip::tooltip_view(text.clone(), shortcut.clone(), instant, cx);
            shown.update(cx, |shown, _| *shown = Some((text, shortcut, view.clone())));
            view
        }
    };
    div()
        .id(child_id(id, "hint"))
        .absolute()
        .top_full()
        .left_0()
        .mt(px(6.))
        .child(
            deferred(anchored().snap_to_window_with_margin(px(8.)).child(view))
                .with_priority(gpui_kit::base::POPUP_PRIORITY + 1),
        )
        .into_any_element()
}
#[cfg(test)]
#[path = "../../../../../tests/regression/ui/component/po_ui/components/hint.rs"]
mod component_tests;
