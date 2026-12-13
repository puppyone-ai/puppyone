use gpui_kit::{Styled, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    pane()
        .rounded_lg()
        .border_1()
        .border_color(rgba(0xff528999))
        .child(pane_header())
        .child(pane_content().flex_1())
}
