use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

/// One computer in the sidebar's top row: its mark in the computer's own
/// colour on a bare 36px tile. Colours are left to the native theme, which
/// selects and hovers a computer the way it does a conversation row below.
/// A skin may name fixed card, hover and selected colours instead.
pub fn view() -> Widget {
    computer_tile()
        .w(px(36.))
        .h(px(36.))
        .rounded(px(9.))
        .items_center()
        .justify_center()
        .child(computer_icon().w(px(21.)).h(px(21.)))
}
