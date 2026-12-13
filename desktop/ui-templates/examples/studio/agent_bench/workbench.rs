use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    workbench()
        .bg(rgb(0x16233d))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(pane_tree().flex_1())
}
