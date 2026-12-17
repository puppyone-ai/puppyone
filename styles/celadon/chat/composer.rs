//! A rounded white card with a round send button in the accent green.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .rounded(px(18.))
        .bg(c(0xffffff, 0x1d2723))
        .border_1()
        .border_color(c(0xd3ddd8, 0x2a3833))
        .child(attachments())
        .child(text_editor().px(px(11.)).pt(px(12.)))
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
                        .size(px(30.))
                        .rounded_full()
                        .bg(c(0x2e7d6b, 0x5fc1a6))
                        .text_color(c(0xffffff, 0x0d1311))
                        .running_bg(c(0xd08a2e, 0xe3a44f))
                        .busy_bg(c(0x7fb8a6, 0x3d8c78))
                        .disabled_bg(c(0x2e7d6b, 0x5fc1a6)),
                ),
        )
}
