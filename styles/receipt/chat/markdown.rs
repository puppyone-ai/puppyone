use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    markdown()
        .child(
            paragraph()
                .font_family("Menlo")
                .text_color(rgb(0x282723))
                .text_size(px(12.))
                .line_height(px(18.)),
        )
        .child(heading().text_color(rgb(0x282723)))
        .child(quote().text_color(rgb(0xb33a24)))
        .child(code_block().bg(rgb(0x282723)).rounded(px(0.)))
        .child(table())
}
