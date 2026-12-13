use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity()
        .show_steps()
        .rounded(px(14.))
        .child(activity_body())
}
