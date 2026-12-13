//! A pane is a frosted card with very round corners.
use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    pane()
        .rounded(px(22.))
        .bg(if dark {
            rgba(0x1e1832bd)
        } else {
            rgba(0xffffffc2)
        })
        .border_1()
        .border_color(if dark {
            rgba(0xc8b4ff1f)
        } else {
            rgba(0xffffffe6)
        })
        .child(pane_header())
        .child(pane_content().flex_1())
}
