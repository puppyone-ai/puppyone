use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0x8cf5a8 } else { 0x13401e });
    terminal_page()
        .child(terminal_grid().flex_1().pt(px(8.)).pb(px(8.)).pl(px(8.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(3.))
                .px(px(8.))
                .py(px(5.))
                .border_t(px(1.))
                .border_color(rgba(if dark { 0x8cf5a848 } else { 0x1e7a3340 }))
                .child(
                    terminal_dimensions()
                        .font_family("Menlo")
                        .text_size(px(11.))
                        .text_color(ink),
                )
                .child(spacer())
                .child(terminal_title().font_family("Menlo").text_size(px(12.)))
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(0.))
                        .border_1()
                        .border_color(ink),
                ),
        )
}
