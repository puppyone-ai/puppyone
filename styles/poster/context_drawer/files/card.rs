use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(11.))
        .gap(px(7.))
        .rounded(px(0.))
        .child(file_item_body())
}
