use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    git_page()
        .bg(rgb(0x170d2c))
        .gap_1()
        .child(text("DELTA  /  变更").text_color(rgb(0x83ebee)).px_2())
        .child(changes_viewport().flex_1())
        .child(git_toolbar())
}
