use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    panel()
        .bg(rgb(0x0c1727))
        .items_center()
        .justify_center()
        .gap_2()
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_col()
                .p_4()
                .bg(rgba(0x091327d8))
                .rounded_xl()
                .child(
                    text("NIGHT SHIFT")
                        .font_bold()
                        .text_size(px(38.))
                        .text_color(rgb(0xfff1d9)),
                )
                .child(text("S T U D I O   /   0 7").text_color(rgb(0xff956d))),
        )
}
