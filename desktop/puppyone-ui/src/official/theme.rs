use puppyone_ui::prelude::*;

pub fn theme(cx: &Appearance) -> Theme {
    Theme {
        canvas: cx.canvas,
        accent: cx.accent,
        user_bubble: None,
    }
}
