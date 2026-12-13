use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    markdown()
        .child(paragraph().text_size(px(15.)).line_height(px(25.)))
        .child(heading().text_color(rgb(0x488f91)))
        .child(quote().text_color(rgb(0x658895)))
        .child(
            code_block()
                .rounded_md()
                .border_1()
                .border_color(rgb(0x5e8b9d)),
        )
        .child(table().rounded_md().bg(rgba(0x83b9cc16)))
}
