use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    workbench()
        .bg(rgb(0x0c0820))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(pane_tree().flex_1())
}
