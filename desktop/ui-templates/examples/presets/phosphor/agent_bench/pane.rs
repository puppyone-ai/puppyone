//! Phosphor: square corners everywhere, one phosphor-green hairline.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    pane()
        .rounded(px(0.))
        .border_1()
        .border_color(rgb(if po_ui_templates::is_dark() {
            0x163220
        } else {
            0xc8d7c5
        }))
        .child(pane_header())
        .child(pane_content().flex_1())
}
