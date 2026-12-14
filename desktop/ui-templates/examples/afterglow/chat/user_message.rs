use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    user_message()
        .rounded_xl()
        .border_1()
        .border_color(rgb(0xff628d))
        .bg(rgba(0x330d2ce0))
        .p_3()
        .gap_1()
        .child(
            text("发射   /   UPLINK    ▴")
                .font_bold()
                .text_size(px(11.))
                .text_color(rgb(0xff93b1)),
        )
        .child(message_body())
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_2()
                .child(message_avatar().bg(rgb(0x59356a)).text_size(px(12.)))
                .child(timestamp().text_size(px(11.)).text_color(rgb(0xd0c4e9)))
                .child(copy_button().rounded_md().text_color(rgb(0x8ffff6))),
        )
}
