//! A card of lighter paper, nearly square, with a seal-red send button.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .rounded(px(3.))
        .bg(c(0xfbf8f1, 0x221e19))
        .border_1()
        .border_color(c(0xd8cdb8, 0x3e372d))
        .child(attachments())
        .child(text_editor().px(px(12.)).pt(px(13.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(28.))
                        .rounded(px(3.))
                        .bg(c(0xb0412c, 0xc9553e))
                        .text_color(c(0xfbf8f1, 0x1c1915))
                        .running_bg(c(0xc08a2a, 0xd9a441))
                        .busy_bg(c(0xc98a7c, 0x7a3a2c))
                        .disabled_bg(c(0xb0412c, 0xc9553e)),
                ),
        )
}
