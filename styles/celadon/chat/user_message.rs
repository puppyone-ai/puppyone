use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(
            message_body()
                .px(px(18.))
                .py(px(8.))
                .rounded_full()
                .text_color(rgb(if dark { 0xddf5ec } else { 0x143a30 })),
        )
        .child(message_actions())
}
