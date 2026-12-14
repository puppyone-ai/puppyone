use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    browser_page()
        .gap_1()
        .bg(rgb(0x1c1638))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_1()
                .p_1()
                .child(back_button())
                .child(url_label())
                .child(open_external_button())
                .child(reload_button()),
        )
        .child(browser_viewport().flex_1().rounded_lg())
}
