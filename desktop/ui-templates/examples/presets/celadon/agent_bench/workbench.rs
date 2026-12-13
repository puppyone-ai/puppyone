//! The tray: every pane floats on it as a card.
use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let tray = if po_ui_templates::is_dark() {
        0x0d1311
    } else {
        0xdce5e0
    };
    workbench()
        .p(gpui_kit::px(10.))
        .bg(rgb(tray))
        .child(pane_tree().flex_1())
}
