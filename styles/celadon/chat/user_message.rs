use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    user_message()
        .child(message_body().rounded_full().text_color(rgb(if dark {
            0xddf5ec
        } else {
            0x143a30
        })))
        .child(message_actions())
}
