use po_ui_templates::surface::*;

pub fn view() -> Widget {
    activity().show_steps().child(activity_body())
}
