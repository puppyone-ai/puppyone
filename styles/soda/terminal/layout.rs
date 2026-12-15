use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0xb39dff } else { 0x6a4cff });
    terminal_page()
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .px(px(12.))
                .py(px(5.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xc8b4ff34 } else { 0x694cd337 }))
                .child(shell_icon().size(px(16.)).text_color(ink))
                .child(terminal_title().font_weight(gpui_kit::FontWeight(600.)))
                .child(spacer())
                .child(terminal_status().text_size(px(12.)).text_color(ink))
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(18.))
                        .border_1()
                        .border_color(ink),
                ),
        )
        .child(terminal_grid().flex_1().pt(px(16.)).pb(px(16.)).pl(px(16.)))
}
