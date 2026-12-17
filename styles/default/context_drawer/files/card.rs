use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(10.))
        .gap(px(10.))
        .rounded(px(7.))
        .child(file_item_body())
}
