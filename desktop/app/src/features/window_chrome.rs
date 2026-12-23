//! Native window caption behaviour shared by the shell, pane titles and appearances.
use gpui::{prelude::*, *};

/// Windows handles dragging, double-click zoom and the system menu through
/// HTCAPTION. Other platforms need explicit press handlers for the same gestures.
pub(crate) fn drag_area(area: Stateful<Div>) -> Stateful<Div> {
    let conventions = crate::platform::conventions::Conventions::current();
    area.window_control_area(WindowControlArea::Drag)
        .cursor(CursorStyle::Arrow)
        .when(!conventions.native_nonclient_window_controls, |d| {
            d.on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    start_window_move(window);
                }
            })
            .on_mouse_down(MouseButton::Right, |e, window, _| {
                window.show_window_menu(e.position);
            })
        })
}

/// The window follows the pointer. The test platform has no window to
/// move: tests count the requests instead.
fn start_window_move(window: &mut Window) {
    #[cfg(test)]
    {
        let _ = window;
        WINDOW_MOVES.with(|n| n.set(n.get() + 1));
    }
    #[cfg(not(test))]
    window.start_window_move();
}

#[cfg(test)]
thread_local! {
    /// Window moves asked for by a press on window drag space (tests).
    pub static WINDOW_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
