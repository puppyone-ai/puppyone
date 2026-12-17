use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    screen_page()
        .gap(px(7.))
        .child(screen_viewport().flex_1())
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(7.))
                .py(px(4.))
                .gap(px(7.))
                .rounded(px(18.))
                .bg(rgb(if dark { 0x262040 } else { 0xffffff }))
                .child(control_button())
                .child(screenshot_button())
                .child(spacer())
                .child(screen_expand_button())
                .child(display_options())
                .child(status_led())
                .child(power_button()),
        )
}
