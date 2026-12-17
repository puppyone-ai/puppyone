use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0x8fd8c2 } else { 0x236354 });
    terminal_page()
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(11.))
                .py(px(5.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0x80ceb630 } else { 0x2e7d6b30 }))
                .child(terminal_title().text_size(px(13.)))
                .child(spacer())
                .child(terminal_status().text_color(ink).text_size(px(12.)))
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(ink),
                ),
        )
        .child(terminal_grid().flex_1().pt(px(14.)).pb(px(14.)).pl(px(14.)))
}
