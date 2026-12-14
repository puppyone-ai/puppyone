use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    history_page()
        .bg(rgb(0x150f2b))
        .gap_1()
        .child(history_toolbar())
        .child(text("REWIND  /  历史").text_color(rgb(0xffb968)).px_2())
        .child(history_footer())
        .child(history_viewport().flex_1())
}
