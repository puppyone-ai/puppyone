//! Square, a 2px rule, and a black send block with a yellow arrow.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .shadow(drop_shadow(6., 6., 0., c(0x0a0a0a, 0xf4f1e8)))
        .rounded(px(0.))
        .bg(c(0xffffff, 0x111111))
        .border_2()
        .border_color(c(0x0a0a0a, 0xf4f1e8))
        .child(attachments())
        .child(text_editor().px(px(11.)).pt(px(12.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(32.))
                        .rounded(px(0.))
                        .bg(c(0x0a0a0a, 0xffd83a))
                        .text_color(c(0xffd83a, 0x0a0a0a))
                        .running_bg(c(0xff4d1a, 0xff5a2a))
                        .busy_bg(c(0x555555, 0x8a7a2a))
                        .disabled_bg(c(0x0a0a0a, 0xffd83a)),
                ),
        )
}
