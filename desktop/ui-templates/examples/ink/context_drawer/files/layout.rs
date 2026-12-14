use gpui_kit::{Styled, px, rgb};
use po_ui_templates::{is_dark, surface::*};

pub fn view() -> Widget {
    let (paper, accent) = if is_dark() {
        (0x141027, 0x78f3da)
    } else {
        (0xfffbf4, 0x00685d)
    };

    files_page()
        .bg(rgb(paper))
        .gap_1()
        .child(
            stack()
                .flex_row()
                .items_center()
                .px_2()
                .child(back_button())
                .child(forward_button())
                .child(breadcrumb())
                .child(search_button()),
        )
        .child(
            stack()
                .flex_row()
                .items_center()
                .px_3()
                .child(text("夜航书架").text_size(px(15.)).text_color(rgb(accent)))
                .child(spacer())
                .child(view_switcher()),
        )
        .child(file_viewport().flex_1())
}
