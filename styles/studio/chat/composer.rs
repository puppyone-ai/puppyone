//! Docked and ruled: small radius, hairline, the PuppyOne orange send key.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .rounded(px(6.))
        .bg(c(0xfbfbfa, 0x121315))
        .border_1()
        .border_color(c(0xe4e4e2, 0x2a2c31))
        .child(attachments())
        .child(text_editor().px(px(10.)).pt(px(11.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(26.))
                        .rounded(px(5.))
                        .bg(c(0xf26b12, 0xfa7a22))
                        .text_color(c(0xffffff, 0x121315))
                        .running_bg(c(0x1b1c1e, 0xd6d8dc))
                        .busy_bg(c(0xf6a26a, 0x8a4a1c))
                        .disabled_bg(c(0xf26b12, 0xfa7a22)),
                ),
        )
}
