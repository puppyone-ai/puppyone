use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    screen_page()
        .gap(px(3.))
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(3.))
                .py(px(4.))
                .gap(px(3.))
                .rounded(px(0.))
                .bg(rgb(if dark { 0x0b140e } else { 0xf5f8f3 }))
                .child(control_button())
                .child(screenshot_button())
                .child(spacer())
                .child(screen_expand_button())
                .child(display_options())
                .child(status_led())
                .child(power_button()),
        )
        .child(screen_viewport().flex_1())
}
