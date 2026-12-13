use gpui_kit::{Styled, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    files_state()
        .p_2()
        .gap_2()
        .items_center()
        .justify_center()
        .bg(rgba(0x140f27a8))
        .child(text("ARCHIVE  /  资料库").text_color(rgb(0x7ef5db)))
        .child(notice_body())
        .child(notice_action().rounded_lg().bg(rgb(0x483368)))
}
