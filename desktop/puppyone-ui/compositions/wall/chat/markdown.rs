use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(
            paragraph()
                .font_family("Helvetica Neue")
                .text_color(rgb(if dark { 0xe7e9ec } else { 0x15171a }))
                .text_size(px(15.))
                .line_height(px(24.)),
        )
        .child(heading().text_color(rgb(if dark { 0xe7e9ec } else { 0x15171a })))
        .child(quote().text_color(rgb(if dark { 0x6aa8ff } else { 0x2f6fe4 })))
        .child(
            code_block()
                .bg(rgb(if dark { 0x0e1013 } else { 0xf3f4f6 }))
                .rounded(px(10.)),
        )
        .child(table())
}
