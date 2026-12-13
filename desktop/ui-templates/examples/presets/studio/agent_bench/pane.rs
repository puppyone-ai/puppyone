use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    pane()
        .rounded(px(1.))
        .child(pane_header())
        .child(pane_content().flex_1())
}
