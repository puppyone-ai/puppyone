use gpui_kit::{Styled, base::StyledExt, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    markdown()
        .child(paragraph().text_color(c(0x0a0a0a, 0xf4f1e8)))
        .child(heading().font_bold().text_color(c(0x0a0a0a, 0xffd83a)))
        .child(quote().text_color(c(0x0a0a0a, 0xf4f1e8)))
        .child(
            code_block()
                .rounded(px(0.))
                .bg(c(0xffffff, 0x000000))
                .border_2()
                .border_color(c(0x0a0a0a, 0xf4f1e8)),
        )
        .child(table().rounded(px(0.)))
}
