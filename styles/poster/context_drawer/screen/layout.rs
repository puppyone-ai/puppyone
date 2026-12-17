use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    screen_page()
        .gap(px(5.))
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(5.))
                .py(px(4.))
                .gap(px(5.))
                .rounded(px(0.))
                .bg(rgb(if dark { 0x1a1a1a } else { 0xffffff }))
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
