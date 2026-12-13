use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    composer()
        .rounded_xl()
        .bg(rgba(0x160e30f4))
        .border_2()
        .border_color(rgb(0xffb85e))
        .gap_1()
        .child(attachments())
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(model_picker())
                .child(spacer())
                .gap_2()
                .child(visibility_toggle())
                .child(sync_toggle())
                .child(attach_button().rounded_full().bg(rgba(0x9765fa55))),
        )
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(text_editor())
                .child(
                    primary_action()
                        .size(px(32.))
                        .rounded_full()
                        .bg(rgb(0x68fce6))
                        .text_color(rgb(0x160d26))
                        .running_bg(rgb(0xff7090))
                        .busy_bg(rgb(0xffbf72))
                        .disabled_bg(rgb(0x736685)),
                ),
        )
}
