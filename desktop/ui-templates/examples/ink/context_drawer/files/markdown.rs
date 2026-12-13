use gpui_kit::{Styled, px, rgb};
use po_ui_templates::{is_dark, surface::*};

pub fn view() -> Widget {
    let (paper, ink, title, accent, code, cells) = if is_dark() {
        (0x141027, 0xf3efff, 0xffd688, 0x78f3da, 0x09091c, 0x241d42)
    } else {
        (0xfffbf4, 0x262037, 0x963e14, 0x00685d, 0xf1edf8, 0xf9f0df)
    };

    markdown()
        .column_width(px(620.))
        .gutter(px(28.))
        .bg(rgb(paper))
        .child(
            paragraph()
                .text_size(px(17.))
                .line_height(px(29.))
                .text_color(rgb(ink)),
        )
        .child(heading().text_color(rgb(title)))
        .child(quote().text_color(rgb(accent)))
        .child(code_block().bg(rgb(code)).text_color(rgb(ink)))
        .child(table().bg(rgb(cells)).text_color(rgb(ink)))
}
