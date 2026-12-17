use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(
            message_body()
                .px(px(15.))
                .py(px(6.))
                .font_family("Georgia")
                .italic()
                .text_size(px(17.))
                .line_height(px(27.))
                .rounded(px(0.))
                .border_l(px(3.))
                .border_color(rgb(if dark { 0xe5806a } else { 0xb0412c })),
        )
        .child(message_actions())
}
