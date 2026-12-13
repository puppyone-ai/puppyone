use gpui_kit::{Styled, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    user_message()
        .rounded_lg()
        .p_2()
        .bg(rgba(0x528adc1a))
        .child(message_body())
        .child(message_actions())
}
