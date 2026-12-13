use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    markdown()
        .column_width(px(620.))
        .gutter(px(28.))
        .bg(rgb(0x141027))
        .child(
            paragraph()
                .text_size(px(17.))
                .line_height(px(29.))
                .text_color(rgb(0xf3efff)),
        )
        .child(heading().text_color(rgb(0xffd688)))
        .child(quote().text_color(rgb(0x78f3da)))
        .child(code_block().bg(rgb(0x09091c)).text_color(rgb(0xc3d3ff)))
        .child(table().bg(rgb(0x241d42)).text_color(rgb(0xf6ecff)))
}
