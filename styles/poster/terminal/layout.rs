use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0xffd83a } else { 0x0a0a0a });
    terminal_page()
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .px(px(11.))
                .py(px(5.))
                .border_b(px(2.))
                .border_color(rgba(if dark { 0xf4f1e8ff } else { 0x0a0a0aff }))
                .child(
                    terminal_title()
                        .font_weight(gpui_kit::FontWeight(700.))
                        .text_size(px(15.)),
                )
                .child(spacer())
                .child(terminal_status().text_color(ink))
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(0.))
                        .border_1()
                        .border_color(ink),
                ),
        )
        .child(terminal_grid().flex_1().pt(px(12.)).pb(px(12.)).pl(px(12.)))
}
