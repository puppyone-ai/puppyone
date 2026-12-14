use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

/// The host owns the live frame and all device actions.
pub fn view() -> Widget {
    screen_page()
        .gap(px(8.))
        .child(screen_viewport().flex_1())
        .child(
            stack()
                .flex_row()
                .items_center()
                .px(px(6.))
                .gap(px(4.))
                .child(control_button())
                .child(screenshot_button())
                .child(spacer())
                .child(screen_expand_button())
                .child(display_options())
                .child(status_led())
                .child(power_button()),
        )
}
