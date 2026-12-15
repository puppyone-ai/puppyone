use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(8.))
        .gap(px(5.))
        .rounded(px(0.))
        .child(file_item_body())
}
