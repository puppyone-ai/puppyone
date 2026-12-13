use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity()
        .show_steps()
        .rounded(px(0.))
        .child(activity_body())
}
