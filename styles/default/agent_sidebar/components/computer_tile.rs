use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

/// One computer in the sidebar's top row: its mark in the computer's own
/// colour on a bare 32px tile. Colours are left to the native theme, which
/// selects and hovers a computer the way it does a conversation row below.
/// A skin may name fixed card, hover and selected colours instead.
pub fn view() -> Widget {
    computer_tile()
        .w(px(32.))
        .h(px(32.))
        .rounded(px(8.))
        .items_center()
        .justify_center()
        .child(computer_icon().w(px(18.)).h(px(18.)))
}
