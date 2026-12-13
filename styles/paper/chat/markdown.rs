//! Reading type a size up, quotes in the seal red, code set between rules.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    markdown()
        .child(
            paragraph()
                .font_family("Georgia")
                .text_size(px(16.))
                .line_height(px(27.))
                .text_color(c(0x2a241d, 0xe9e0d0)),
        )
        .child(
            heading()
                .font_family("Georgia")
                .text_color(c(0x2a241d, 0xe9e0d0)),
        )
        .child(
            quote()
                .font_family("Georgia")
                .text_color(c(0xb0412c, 0xe5806a)),
        )
        .child(
            code_block()
                .rounded(px(2.))
                .bg(c(0xfbf8f1, 0x221e19))
                .border_1()
                .border_color(c(0xdcd2bf, 0x342e26)),
        )
        .child(table())
}
