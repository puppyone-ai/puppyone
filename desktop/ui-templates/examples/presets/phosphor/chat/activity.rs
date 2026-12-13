use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity()
        .show_steps()
        .rounded(gpui_kit::px(0.))
        .child(activity_body())
}
