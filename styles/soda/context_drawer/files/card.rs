use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(12.))
        .gap(px(9.))
        .rounded(px(18.))
        .child(file_item_body())
}
