//! A pane is a card with big soft corners and a hairline edge.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    pane()
        .bg(rgb(if dark { 0x161e1b } else { 0xf8faf9 }))
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(if dark { 0x24302b } else { 0xd3ddd8 }))
        .child(pane_header())
        .child(pane_content().flex_1())
}
