use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(
            message_body()
                .px(px(10.))
                .py(px(5.))
                .font_family("Menlo")
                .font_weight(gpui_kit::FontWeight(600.))
                .rounded(px(0.))
                .text_color(rgb(if dark { 0xb5ffc9 } else { 0x0b2e14 })),
        )
        .child(message_actions())
}
