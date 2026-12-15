use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_page()
        .column_width(px(680.))
        .gutter(px(24.))
        .child(task_bar())
        .child(status_region().pt(px(10.)))
        .child(transcript_region().flex_1())
        .child(empty_state())
        .child(dock().pt(px(8.)).pb(px(20.)))
}
