use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    workbench().child(pane_tree().flex_1())
}
