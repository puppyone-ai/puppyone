//! Paper: the conversation is set on a sheet with a quiet grain.
use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_page()
        .column_width(px(680.))
        .user_messages_left()
        .gutter(px(24.))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(task_bar())
        .child(status_region())
        .child(transcript_region().flex_1())
        .child(empty_state())
        .child(dock())
}
