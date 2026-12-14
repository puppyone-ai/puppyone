use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_card().rounded(px(6.)).gap(px(6.)).child(card_body())
}
