use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

/// One computer in the sidebar's top row: a small card of its own with the
/// computer's mark in its own colour. Colours are left to the native theme:
/// a faint card, a little deeper on hover, and when selected the card tinted
/// with that computer's own colour and ringed in it. A skin may name fixed
/// card, hover and selected colours instead.
pub fn view() -> Widget {
    computer_tile()
        .w(px(40.))
        .h(px(40.))
        .rounded(px(10.))
        .items_center()
        .justify_center()
        .child(computer_icon().w(px(22.)).h(px(22.)))
}
