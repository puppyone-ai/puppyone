//! A wider working column with a tighter gutter.
use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_page()
        .column_width(px(760.))
        .composer_full_width()
        .gutter(px(18.))
        .child(task_bar())
        .child(status_region())
        .child(transcript_region().flex_1())
        .child(empty_state())
        .child(dock())
}
