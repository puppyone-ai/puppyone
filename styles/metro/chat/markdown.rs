use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(
            paragraph()
                .font_family("Helvetica Neue")
                .text_color(rgb(if dark { 0xe9e9ea } else { 0x1d1c1a }))
                .text_size(px(15.))
                .line_height(px(24.)),
        )
        .child(heading().text_color(rgb(if dark { 0xe9e9ea } else { 0x1d1c1a })))
        .child(quote().text_color(rgb(if dark { 0x8e73ff } else { 0x7a5af8 })))
        .child(
            code_block()
                .bg(rgb(if dark { 0x111215 } else { 0xf6f4f0 }))
                .rounded(px(10.)),
        )
        .child(table())
}
