use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    header_actions()
        .gap(px(1.))
        .child(split_right())
        .child(split_down())
        .child(close_pane())
}
