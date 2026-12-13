use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let send = rgb(if dark { 0xe7e9ec } else { 0x15171a });
    composer()
        .rounded(px(12.))
        .bg(rgb(if dark { 0x0e1013 } else { 0xffffff }))
        .border_1()
        .border_color(rgba(if dark { 0xffffff26 } else { 0x10101426 }))
        .child(attachments())
        .child(text_editor())
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(32.))
                        .rounded(px(8.))
                        .bg(send)
                        .text_color(rgb(if dark { 0x14161a } else { 0xffffff }))
                        .disabled_bg(send),
                ),
        )
}
