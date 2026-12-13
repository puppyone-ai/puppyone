use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(paragraph())
        .child(heading())
        .child(quote())
        .child(
            code_block()
                .rounded(px(12.))
                .bg(rgb(if dark { 0x111816 } else { 0xeef3f0 })),
        )
        .child(table())
}
