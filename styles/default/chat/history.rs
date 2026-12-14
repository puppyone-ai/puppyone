use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    session_history()
        .gap(px(6.))
        .child(history_toolbar().px(px(12.)))
        .child(history_viewport().flex_1())
        .child(history_footer().px(px(12.)).pb(px(8.)))
        .child(conversation_row().h(px(32.)).px(px(6.)).rounded(px(6.)))
}
