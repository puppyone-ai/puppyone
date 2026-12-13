use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    terminal_theme()
        .terminal_font("Menlo")
        .text_size(px(14.))
        .line_height(px(21.))
        .text_color(rgb(0xfff5dd))
        .terminal_cursor(CursorShape::Bar, rgb(0x69ffee))
        .selection_color(rgba(0x9463d6ac))
        .ansi_palette(
            [
                0x17112d, 0xff7597, 0x50ebc1, 0xf9c778, 0x89a8ff, 0xcd93ff, 0x62e5f8, 0xf2e6d9,
                0x877baa, 0xffabb4, 0xa3ffdf, 0xffe6ac, 0xb4cfff, 0xedbcff, 0xa5faff, 0xfff9f1,
            ]
            .map(rgb),
        )
}
