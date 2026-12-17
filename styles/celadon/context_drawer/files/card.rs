use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .px(px(11.))
        .gap(px(8.))
        .rounded(px(12.))
        .child(file_item_body())
}
