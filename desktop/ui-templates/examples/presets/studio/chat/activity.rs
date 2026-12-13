//! Each group of steps sits in a ruled box.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity()
        .show_steps()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if po_ui_templates::is_dark() {
            0x222428
        } else {
            0xe4e4e2
        }))
        .child(activity_body())
}
