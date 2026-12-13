use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    preview_page()
        .gap_1()
        .bg(rgb(0x161126))
        .child(
            stack()
                .flex_row()
                .items_center()
                .px_2()
                .gap_2()
                .child(text("READ").text_color(rgb(0x71ffdf)))
                .child(file_name())
                .child(save_status()),
        )
        .child(editor_viewport().flex_1().rounded_lg())
        .child(
            stack()
                .flex_row()
                .items_center()
                .p_1()
                .child(back_button())
                .child(forward_button())
                .child(breadcrumb()),
        )
}
