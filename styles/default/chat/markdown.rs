use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    markdown()
        .child(paragraph())
        .child(heading())
        .child(quote())
        .child(code_block().rounded(px(8.)))
        .child(table())
}
