use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    screen_page()
        .gap(px(6.))
        .child(screen_viewport().flex_1())
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(6.))
                .py(px(4.))
                .gap(px(6.))
                .rounded(px(12.))
                .bg(rgb(if dark { 0x1d2723 } else { 0xf8faf9 }))
                .child(control_button())
                .child(screenshot_button())
                .child(spacer())
                .child(screen_expand_button())
                .child(display_options())
                .child(status_led())
                .child(power_button()),
        )
}
