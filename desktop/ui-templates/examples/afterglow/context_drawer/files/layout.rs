use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    files_page()
        .child(wallpaper("wallpaper.jpg").size_full())
        .bg(rgba(0x090824b0))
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
                .child(
                    text("LIBRARY  /  资料库")
                        .text_size(px(11.))
                        .text_color(rgb(0x78f6dd)),
                )
                .child(spacer())
                .child(view_switcher()),
        )
        .child(file_viewport().flex_1())
}
