//! A 2px rule in the ink colour frames the work.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    pane()
        .rounded(px(0.))
        .border_2()
        .border_color(rgb(if po_ui_templates::is_dark() {
            0xf4f1e8
        } else {
            0x0a0a0a
        }))
        .child(pane_header())
        .child(pane_content().flex_1())
}
