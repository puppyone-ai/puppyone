use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    user_message()
        .child(
            message_body()
                .px(px(16.))
                .py(px(9.))
                .rounded(px(18.))
                .font_family("SF Pro Rounded")
                .text_color(rgb(0xffffff)),
        )
        .child(message_actions())
}
