use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    screen_page()
        .gap_2()
        .p_2()
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_2()
                .p_2()
                .bg(rgba(0x16102bec))
                .rounded_lg()
                .child(status_led())
                .child(connection_status().text_color(rgb(0x75ffdb)))
                .child(spacer())
                .child(display_options())
                .child(screen_expand_button()),
        )
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_1()
                .p_1()
                .bg(rgba(0x1a1239e8))
                .rounded_lg()
                .child(control_button())
                .child(screenshot_button())
                .child(spacer())
                .child(reconnect_button())
                .child(power_button()),
        )
        .child(
            screen_viewport()
                .flex_1()
                .border_2()
                .border_color(rgb(0x6fefdb))
                .rounded_xl()
                .p_1()
                .bg(rgba(0x09061b89)),
        )
        .child(
            text("AFTERGLOW  /  SCREEN")
                .text_color(rgb(0xffb763))
                .text_size(px(11.)),
        )
}
