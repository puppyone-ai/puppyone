use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    markdown()
        .child(paragraph().text_size(px(14.)).line_height(px(23.)))
        .child(heading())
        .child(quote().text_color(c(0xc2560e, 0xf3a35f)))
        .child(
            code_block()
                .rounded(px(5.))
                .bg(c(0xf3f3f2, 0x0c0d0f))
                .border_1()
                .border_color(c(0xe4e4e2, 0x222428)),
        )
        .child(table().rounded(px(5.)))
}
