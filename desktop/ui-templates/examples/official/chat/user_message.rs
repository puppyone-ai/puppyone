use po_ui_templates::surface::*;

pub fn view() -> Widget {
    user_message()
        .child(message_body())
        .child(message_actions())
}
