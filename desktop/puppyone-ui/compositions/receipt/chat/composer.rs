use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let send = rgb(0x282723);
    composer()
        .rounded(px(0.))
        .bg(rgba(0))
        .border_1()
        .border_color(rgba(0))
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
                        .rounded(px(24.))
                        .bg(send)
                        .text_color(rgb(0xffffff))
                        .disabled_bg(send),
                ),
        )
}
