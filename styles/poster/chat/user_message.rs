use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(
            message_body()
                .px(px(16.))
                .py(px(10.))
                .font_weight(gpui_kit::FontWeight(700.))
                .rounded(px(0.))
                .border_2()
                .border_color(rgb(0x0a0a0a))
                .text_color(rgb(0x0a0a0a))
                .shadow(drop_shadow(
                    5.,
                    5.,
                    0.,
                    rgb(if dark { 0xf4f1e8 } else { 0x0a0a0a }),
                )),
        )
        .child(message_actions())
}
