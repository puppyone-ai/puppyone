use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let ink = rgb(if dark { 0xf3a35f } else { 0xc2560e });
    terminal_page()
        .child(terminal_grid().flex_1().pt(px(12.)).pb(px(12.)).pl(px(12.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .px(px(10.))
                .py(px(5.))
                .border_t(px(1.))
                .border_color(rgba(if dark { 0xffffff20 } else { 0x1b1c1e25 }))
                .child(shell_icon().size(px(14.)).text_color(ink))
                .child(terminal_title())
                .child(spacer())
                .child(
                    terminal_dimensions()
                        .text_size(px(11.))
                        .font_family("Menlo"),
                )
                .child(
                    new_terminal_button()
                        .size(px(24.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(ink),
                ),
        )
}
