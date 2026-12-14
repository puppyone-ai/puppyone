use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_tree_row()
        .flex_row()
        .h(px(34.))
        .gap_1()
        .rounded_lg()
        .items_center()
        .selected_bg(rgba(0x6746aacc))
        .hover_bg(rgba(0x59427daa))
        .child(tree_indent().w(px(14.)))
        .child(expand_button())
        .child(file_icon())
        .child(file_name().text_color(rgb(0xffeab3)))
        .child(file_info().text_color(rgb(0x87ccff)))
}
