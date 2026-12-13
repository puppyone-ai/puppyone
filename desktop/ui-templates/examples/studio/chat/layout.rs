use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_page()
        .column_width(px(760.))
        .gutter(px(18.))
        .child(task_bar())
        .child(status_region())
        .child(transcript_region().flex_1())
        .child(empty_state().rounded_xl().bg(rgba(0x43888b18)))
        .child(dock())
}
