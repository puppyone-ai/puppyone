use gpui_kit::{Styled, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity()
        .rounded_md()
        .p_1()
        .bg(rgba(0x6098a219))
        .child(activity_body())
}
