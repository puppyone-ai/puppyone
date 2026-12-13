use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(
            paragraph()
                .font_family("Helvetica Neue")
                .text_color(rgb(if dark { 0xf0eee8 } else { 0x111111 }))
                .text_size(px(19.))
                .line_height(px(28.)),
        )
        .child(heading().text_color(rgb(if dark { 0xf0eee8 } else { 0x111111 })))
        .child(quote().text_color(rgb(if dark { 0xff4b3e } else { 0xe5322d })))
        .child(
            code_block()
                .bg(rgb(if dark { 0xf0eee8 } else { 0x111111 }))
                .rounded(px(0.)),
        )
        .child(table())
}
