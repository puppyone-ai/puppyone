use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_card().rounded(px(8.)).gap(px(10.)).child(card_body())
}
