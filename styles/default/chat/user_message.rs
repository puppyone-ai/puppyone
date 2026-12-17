use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    user_message()
        .child(message_body().px(px(13.)).py(px(7.)).rounded(px(12.)))
        .child(message_actions())
}
