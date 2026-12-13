use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    markdown()
        .child(
            paragraph()
                .font_family("Menlo")
                .text_color(c(0x13401e, 0x8cf5a8)),
        )
        .child(
            heading()
                .font_family("Menlo")
                .text_color(c(0x0b2e14, 0xd6ffe1)),
        )
        .child(
            quote()
                .font_family("Menlo")
                .text_color(c(0x4f7a58, 0x4d9562)),
        )
        .child(
            code_block()
                .rounded(px(0.))
                .bg(rgba(0x00000000))
                .border_1()
                .border_color(c(0x9db9a1, 0x245236)),
        )
        .child(table().rounded(px(0.)))
}
