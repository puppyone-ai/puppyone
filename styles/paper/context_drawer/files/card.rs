use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(12.))
        .gap(px(8.))
        .rounded(px(2.))
        .child(file_item_body())
}
