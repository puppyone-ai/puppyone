use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    screen_page()
        .gap(px(4.))
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(4.))
                .py(px(4.))
                .gap(px(4.))
                .rounded(px(5.))
                .bg(rgb(if dark { 0x1a1c1f } else { 0xffffff }))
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
