use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    assistant_message()
        .p_4()
        .gap_1()
        .rounded_xl()
        .border_1()
        .border_color(rgb(0x43eee3))
        .bg(rgba(0x060d24e6))
        .child(
            text("▮▮▮   收讯    /    DOWNLINK")
                .font_bold()
                .text_size(px(11.))
                .text_color(rgb(0x62fef7)),
        )
        .child(
            agent_identity()
                .font_bold()
                .text_color(rgb(0xffe4a6))
                .text_size(px(16.)),
        )
        .child(message_body())
        .child(
            streaming_indicator()
                .text_size(px(10.))
                .text_color(rgb(0x53fef0)),
        )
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
