use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    pane()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x5e8b9d))
        .child(pane_header())
        .child(pane_content().flex_1())
}
