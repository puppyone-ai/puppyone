use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0xeea08f } else { 0x963523 });
    terminal_page()
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(5.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xe9d6b439 } else { 0x55331c37 }))
                .child(
                    terminal_title()
                        .font_family("Georgia")
                        .italic()
                        .text_size(px(15.)),
                )
                .child(spacer())
                .child(terminal_dimensions().text_size(px(12.)))
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(2.))
                        .border_1()
                        .border_color(ink),
                ),
        )
        .child(terminal_grid().flex_1().pt(px(20.)).pb(px(20.)).pl(px(20.)))
}
