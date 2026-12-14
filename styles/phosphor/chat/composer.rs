//! A square input with a green edge; the send key is an outlined square.
use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .rounded(px(0.))
        .bg(c(0xf5f8f3, 0x08100b))
        .border_1()
        .border_color(c(0x9db9a1, 0x245236))
        .child(attachments())
        .child(text_editor().px(px(8.)).pt(px(9.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(3.))
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(28.))
                        .rounded(px(0.))
                        .bg(rgba(0x00000000))
                        .border_1()
                        .border_color(c(0x13401e, 0x8cf5a8))
                        .text_color(c(0x13401e, 0x8cf5a8))
                        .running_bg(c(0xb86e00, 0xffb347))
                        .busy_bg(c(0xc8d7c5, 0x163220))
                        .disabled_bg(rgba(0x00000000)),
                ),
        )
}
