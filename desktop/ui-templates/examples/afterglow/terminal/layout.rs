use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    terminal_page()
        .bg(rgb(0x070819))
        .p(px(10.))
        .gap(px(6.))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_row()
                .items_center()
                .px_2()
                .py_1()
                .gap_2()
                .rounded_lg()
                .bg(rgba(0x150e32df))
                .child(shell_icon().text_color(rgb(0x56ffe1)))
                .child(
                    text("LIVE  /  PTY")
                        .text_color(rgb(0xffbb70))
                        .text_size(px(11.)),
                )
                .child(terminal_title().text_color(rgb(0xf9efff)))
                .child(spacer())
                .child(new_terminal_button().bg(rgb(0x693a84)).rounded_full()),
        )
        .child(
            terminal_grid()
                .flex_1()
                .p_2()
                .rounded_lg()
                .bg(rgba(0x070719b0)),
        )
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .bg(rgba(0x110c20ca))
                .rounded_md()
                .child(
                    terminal_status()
                        .text_size(px(11.))
                        .text_color(rgb(0x64fbe5)),
                )
                .child(spacer())
                .child(
                    terminal_dimensions()
                        .text_size(px(11.))
                        .text_color(rgb(0xf5d28c)),
                ),
        )
}
