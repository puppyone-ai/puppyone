use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    header_actions()
        .gap_1()
        .child(split_down())
        .child(split_right())
        .child(close_pane())
}
