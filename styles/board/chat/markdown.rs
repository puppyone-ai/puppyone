use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(
            paragraph()
                .font_family("Helvetica Neue")
                .text_color(rgb(if dark { 0xededed } else { 0x22211f }))
                .text_size(px(15.))
                .line_height(px(24.)),
        )
        .child(heading().text_color(rgb(if dark { 0xededed } else { 0x22211f })))
        .child(quote().text_color(rgb(if dark { 0x6aa8ff } else { 0x3b6fe0 })))
        .child(
            code_block()
                .bg(rgb(if dark { 0x121212 } else { 0xf5f4f1 }))
                .rounded(px(10.)),
        )
        .child(table())
}
