//! Keep the terminal and transcript in the same typeface.
use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let theme = terminal_theme()
        .terminal_font("Menlo")
        .text_size(px(13.))
        .line_height(px(19.));
    if dark {
        theme
            .text_color(rgb(0x8cf5a8))
            .terminal_cursor(CursorShape::Block, rgb(0x8cf5a8))
            .selection_color(rgba(0x8cf5a855))
            .ansi_palette(
                [
                    0x0b140e, 0xff7a6b, 0x8cf5a8, 0xffb347, 0x6fd6c4, 0xb4f0c0, 0x79de93, 0xd6ffe1,
                    0x2f6340, 0xff9a8d, 0xb5ffc9, 0xffcc80, 0x99eedd, 0xd2ffdc, 0xa5f5bb, 0xf0fff4,
                ]
                .map(rgb),
            )
    } else {
        theme
            .text_color(rgb(0x13401e))
            .terminal_cursor(CursorShape::Block, rgb(0x13401e))
            .selection_color(rgba(0x13401e33))
            .ansi_palette(
                [
                    0x13401e, 0xb3261e, 0x1e7a33, 0xb86e00, 0x1f6f6a, 0x4f6a2e, 0x2e7a5a, 0x8aa88f,
                    0x4f7a58, 0xc94a3f, 0x2f9a48, 0xcc8a1f, 0x2d8a84, 0x66853c, 0x3f9472, 0x0b2e14,
                ]
                .map(rgb),
            )
    }
}
