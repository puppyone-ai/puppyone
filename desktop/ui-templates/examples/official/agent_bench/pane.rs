use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    pane().child(pane_header()).child(pane_content().flex_1())
}
