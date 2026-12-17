use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(
            message_body()
                .px(px(12.))
                .py(px(7.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if dark { 0x404245 } else { 0xe2e2df })),
        )
        .child(message_actions())
}
