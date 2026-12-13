use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    markdown()
        .child(
            paragraph()
                .text_size(px(16.))
                .line_height(px(25.))
                .text_color(rgb(0xf0f7ff)),
        )
        .child(heading().text_color(rgb(0xffe18d)))
        .child(quote().text_color(rgb(0x68f8e4)))
        .child(
            code_block()
                .rounded_md()
                .border_1()
                .border_color(rgba(0x897cff99))
                .bg(rgba(0x090820eb))
                .child(
                    stack()
                        .flex_row()
                        .items_center()
                        .p_2()
                        .gap_2()
                        .child(text("SOURCE").text_size(px(10.)).text_color(rgb(0xd5b0fe)))
                        .child(code_language().text_size(px(12.)).text_color(rgb(0x79eeca)))
                        .child(spacer())
                        .child(copy_button()),
                ),
        )
        .child(table().rounded_md().bg(rgba(0x69f9f521)))
}
