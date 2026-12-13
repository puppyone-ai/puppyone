//! The candy wallpaper runs behind every pane.
use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    workbench()
        .p(gpui_kit::px(10.))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(pane_tree().flex_1())
}
